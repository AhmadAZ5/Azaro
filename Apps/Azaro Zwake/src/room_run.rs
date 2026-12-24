// Headless background room runner: executes a Main-delegated goal in a room folder and reports back to /main
use crate::app::{AUTOPILOT, MEMORY_HOWTO, run_check};
use crate::chat::{self, Entry, YOU};
use crate::desk;
use crate::final_check::{self, Drive, Verdict};
use crate::guard;
use crate::hq;
use crate::learn::{self, JobType, Learn};
use crate::link::{Event, Job, Link, Msg, RoomEvent, Stopper};
use crate::metrics;
use crate::options;
use crate::pipeline::{Next, Pipeline, REPAIRS, Stage};
use crate::save;
use crate::store::{self, Store};
use crate::team::{self, Kind, Member, display};
use crate::claude;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// How his coursework check list question begins, the window never answers that one for him
pub const CHECK_LIST: &str = "Check list for";
const CHECK_SCRIPT: &str = ".zwake/work/check.py";
/// One agent turn, not counting the time it waits on his yes. A step past this is stuck
const MAX_TURN: Duration = Duration::from_secs(90 * 60);

pub struct RoomJobConfig {
    pub id: u64,
    pub room_name: String,
    pub room_path: PathBuf,
    pub data_dir: PathBuf,
    pub goal: String,
    /// Only /main can grant allow/autopilot to a room run; never read from project files or workers
    main_allow: bool,
    pub stop: Stopper,
    pub cancel: Arc<AtomicBool>,
    pub tx: Sender<Msg>,
    /// where the final check keeps its screenshots
    pub checks: PathBuf,
    /// Azaro Terminal, which drives the app in the final check
    pub terminal: Option<PathBuf>,
    /// the Claude model Zwake picked for this job, None keeps each member's own
    pub claude_model: Option<String>,
}

impl RoomJobConfig {
    /// Constructs a room run authorized exclusively by /main
    pub fn from_main(
        id: u64,
        room_name: String,
        room_path: PathBuf,
        data_dir: PathBuf,
        goal: String,
        stop: Stopper,
        cancel: Arc<AtomicBool>,
        tx: Sender<Msg>,
    ) -> Self {
        let checks = data_dir.join("checks");
        let terminal = desk::find_app_exe(&std::env::current_exe().unwrap_or_default(), "Azaro Terminal");
        Self { id, room_name, room_path, data_dir, goal, main_allow: true, stop, cancel, tx, checks, terminal, claude_model: None }
    }

    #[cfg(test)]
    pub(crate) fn with_allow_for_test(
        id: u64,
        room_name: String,
        room_path: PathBuf,
        data_dir: PathBuf,
        goal: String,
        main_allow: bool,
        stop: Stopper,
        cancel: Arc<AtomicBool>,
        tx: Sender<Msg>,
    ) -> Self {
        Self { main_allow, ..Self::from_main(id, room_name, room_path, data_dir, goal, stop, cancel, tx) }
    }

    fn send(&self, event: RoomEvent) {
        let _ = self.tx.send(Msg::From(self.room_name.clone(), Event::Room { id: self.id, event }));
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

pub(crate) fn able(member: &Member) -> bool {
    member.alive && !member.muted && !member.banned && !member.is_doctor() && member.kind.wired()
}

/// Resumes `last` saved members from the room's `.zwake/settings.json`, or initializes a default team if none can work
pub fn resolve_team(store: &Store) -> Vec<Member> {
    let saved = store.team();
    let mut active: Vec<Member> = saved
        .into_iter()
        .filter(|m| m.last && m.kind.wired())
        .map(|mut m| {
            if !m.banned && !m.muted {
                m.alive = true;
            }
            m
        })
        .collect();
    if active.iter().any(able) {
        for member in &active {
            let _ = store.ensure(&member.name);
        }
        return active;
    }
    let mut z = Member::new("z", Kind::Claude);
    z.alive = true;
    z.promoted = true;
    z.model = Some("sonnet".into());
    let mut sara = Member::new("sara", Kind::Gemini);
    sara.alive = true;
    active = vec![z, sara];
    for member in &active {
        let _ = store.ensure(&member.name);
    }
    let _ = store.save_team(&team::to_json(&active));
    active
}

/// Selects `(builders, reviewer, head)` for the room's team (`head` prefers `promoted`, then Claude, then first able)
pub fn select_roles(team: &[Member]) -> Option<(Vec<String>, String, String)> {
    select_roles_with(team, &Learn::default(), JobType::Build)
}

/// Same as `select_roles`, ranking candidate builders by learned performance for `job_type` once `MIN_RUNS` is reached
pub fn select_roles_with(team: &[Member], learn: &Learn, job_type: JobType) -> Option<(Vec<String>, String, String)> {
    let able_indices: Vec<usize> = (0..team.len()).filter(|&i| able(&team[i])).collect();
    let &first = able_indices.first()?;
    let head = able_indices
        .iter()
        .copied()
        .find(|&i| team[i].promoted)
        .or_else(|| able_indices.iter().copied().find(|&i| team[i].kind == Kind::Claude))
        .unwrap_or(first);
    let judge = able_indices
        .iter()
        .copied()
        .find(|&i| team[i].paid() && team[i].promoted)
        .or_else(|| able_indices.iter().copied().find(|&i| team[i].paid()))
        .unwrap_or(head);
    let builder_indices: Vec<usize> = if able_indices.len() == 1 {
        vec![first]
    } else {
        let free: Vec<usize> = able_indices.iter().copied().filter(|&i| i != judge && !team[i].paid()).collect();
        if !free.is_empty() {
            free
        } else {
            let others: Vec<usize> = able_indices.iter().copied().filter(|&i| i != judge).collect();
            if !others.is_empty() { others } else { vec![first] }
        }
    };
    let candidates: Vec<(String, String)> = builder_indices
        .iter()
        .map(|&i| (team[i].name.clone(), learn::configured_model(&team[i])))
        .collect();
    let ranked = learn.rank_builders(&candidates, job_type);
    let builder = ranked
        .first()
        .and_then(|name| team::find(team, name))
        .unwrap_or(builder_indices[0]);
    let reviewer = if judge != builder {
        judge
    } else {
        able_indices.iter().copied().find(|&i| i != builder).unwrap_or(builder)
    };
    Some((vec![team[builder].name.clone()], team[reviewer].name.clone(), team[head].name.clone()))
}

/// Risky or settings-loosening actions always require Eng.Awni's approval, even under main-granted allow
pub fn allow_decision(main_allow: bool, tool: &str, input: &Value) -> Result<(), String> {
    allow_decision_for(main_allow, None, false, tool, input)
}

/// Checks whether a tool call may run in a room; only the builder gets in-room edit auto-allow via `auto_allows`
pub(crate) fn allow_decision_for(main_allow: bool, room: Option<&Path>, allow_edits: bool, tool: &str, input: &Value) -> Result<(), String> {
    if let crate::doors::Gate::Ask(why) = crate::doors::gate(tool, input) {
        return Err(format!("RISKY: {why}"));
    }
    if main_allow
        || guard::is_routine_read(tool, input)
        || guard::safe_command(room, tool, input)
        || (allow_edits && room.is_some_and(|dir| crate::app::auto_allows(crate::options::AfterGo::Edits, dir, tool, input)))
    {
        return Ok(());
    }
    Err("approval required".into())
}

/// Parses the room head's single-question check ("does it do the job for Eng.Awni?")
pub fn parse_head_verdict(reply: &str) -> (bool, String) {
    let trimmed = reply.trim();
    for line in trimmed.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let upper = line.to_ascii_uppercase();
        if upper == "YES" || upper.starts_with("YES:") || upper.starts_with("YES,") || upper.starts_with("YES ") {
            let rest = line[3..].trim_start_matches([':', ',', '-', ' ']).trim();
            let summary = if rest.is_empty() { trimmed.to_string() } else { rest.to_string() };
            return (true, summary);
        }
        if upper == "NO" || upper.starts_with("NO:") || upper.starts_with("NO,") || upper.starts_with("NO ") {
            let rest = line[2..].trim_start_matches([':', ',', '-', ' ']).trim();
            let summary = if rest.is_empty() { trimmed.to_string() } else { rest.to_string() };
            return (false, summary);
        }
    }
    (false, trimmed.to_string())
}

fn spawn_real_turn(kind: Kind, job: Job, link: Link) {
    thread::spawn(move || {
        if kind == Kind::Claude && job.model.as_deref().and_then(claude::gateway).is_some_and(|(by, _)| by == "omni") {
            let _ = crate::omni::switch(Some(true));
        }
        let res = crate::agent::run(kind, job, &link);
        link.send(Event::Done(res.err().map(|e| e.to_string())));
    });
}

fn ask_approval(cfg: &RoomJobConfig, who: &str, name: &str, details: Vec<String>) -> bool {
    if cfg.cancelled() {
        return false;
    }
    let (reply, rx) = channel();
    cfg.send(RoomEvent::AskApproval { who: who.into(), name: name.into(), details, reply });
    rx.recv().unwrap_or(false) && !cfg.cancelled()
}

fn ask_product(cfg: &RoomJobConfig, who: &str, question: &str) -> Option<String> {
    if cfg.cancelled() {
        return None;
    }
    let (reply, rx) = channel();
    cfg.send(RoomEvent::AskProduct { who: who.into(), question: question.into(), reply });
    match rx.recv() {
        Ok(Some(ans)) if !cfg.cancelled() => Some(ans),
        _ => None,
    }
}

fn room_briefing(member: &Member, team: &[Member], store: &Store) -> String {
    let me = display(&member.name);
    let crown = if member.promoted {
        "You are Eng.Awni's right hand: restate what you understood first, keep small or polish requests small, and ask for go before changing any files.\n"
    } else {
        ""
    };
    let roster: Vec<String> = team.iter().filter(|m| able(m)).map(|m| format!("{} ({}, {})", display(&m.name), m.role(), m.model_label())).collect();
    let full = format!(
        "You are {me}, working in Azaro Zwake. This is the global chat, other AIs read it too.\n{crown}{AUTOPILOT}{MEMORY_HOWTO}The team: {}.\n\
         Eng.Awni uses slash commands (/plan, /save, /undo, /setup, /fullsecurity, /model name model, /pick free|haiku|sonnet|opus|team, /help); do not run them yourself. They are Zwake's own commands, never Claude Code commands, and Zwake is a multi AI chat, not a Claude Code wrapper.\n\
         Read AGENTS.md first if present. Never open or change another AI's folder inside .zwake.\n\
         {HOUSE_RULE}\n\
         Run and show things with Azaro apps (Azaro Terminal and the others), never open a cmd or PowerShell window. \
         When an Azaro app lacks something you need, add one line to {}\\<app>\\docs\\Missing features.md.\n\n{}",
        roster.join(", "),
        desk::apps_folder(),
        store.briefing()
    );
    crate::chat::trim_at_boundary(&full, crate::store::system_cap(&store.data))
}

/// Eng.Awni's folders hold only what should be there
const HOUSE_RULE: &str = "Keep his folders clean: deliverables (reports, notebooks) go in the project's FINAL folder when it has one. \
    Every script, draft, figure source and working file you need goes in .zwake/work inside that project. Leave nothing else behind.";

/// New or edited files of a project with a FINAL folder that are neither there nor in .zwake
fn strays(room: &std::path::Path, changed: &[String]) -> Vec<String> {
    changed
        .iter()
        .filter_map(|line| line.strip_suffix(" (added)"))
        .filter(|file| {
            let file = std::path::Path::new(file);
            let inside = file.components().any(|c| c.as_os_str().eq_ignore_ascii_case("FINAL") || c.as_os_str() == ".zwake");
            !inside && file.ancestors().skip(1).any(|folder| room.join(folder).join("FINAL").is_dir())
        })
        .map(String::from)
        .collect()
}

fn changed_files(room_path: &std::path::Path, save_name: Option<&str>) -> Vec<String> {
    let Some(name) = save_name else { return Vec::new() };
    save::changes(room_path, name)
        .map(|c| {
            let old = c.restore.iter().map(|f| {
                let tag = if room_path.join(f).exists() { "edited" } else { "deleted" };
                format!("{} ({tag})", f.display())
            });
            let added = c.delete.iter().map(|f| format!("{} (added)", f.display()));
            old.chain(added).take(60).collect()
        })
        .unwrap_or_default()
}

pub fn spawn(cfg: RoomJobConfig) -> thread::JoinHandle<()> {
    thread::spawn(move || execute(cfg, spawn_real_turn, run_check, final_check::drive))
}

/// A command Zwake runs itself, asked about first when risky. None means it was not allowed
fn run_allowed<C>(cfg: &RoomJobConfig, check_runner: &mut C, command: &str) -> (Option<bool>, String)
where
    C: FnMut(&Path, &str, &Stopper) -> (Option<bool>, String),
{
    let input = json!({ "command": command });
    let allowed = match allow_decision(cfg.main_allow, "Bash", &input) {
        Ok(()) => true,
        Err(why) => {
            let mut details = hq::details(&input);
            if why.starts_with("RISKY:") {
                details.insert(0, why);
            }
            ask_approval(cfg, &format!("{}/check", cfg.room_name), "Bash", details)
        }
    };
    if allowed && !cfg.cancelled() { check_runner(&cfg.room_path, command, &cfg.stop) } else { (None, String::new()) }
}

pub(crate) fn execute<F, C, D>(cfg: RoomJobConfig, mut turn_runner: F, mut check_runner: C, mut driver: D)
where
    F: FnMut(Kind, Job, Link),
    C: FnMut(&Path, &str, &Stopper) -> (Option<bool>, String),
    D: FnMut(&Path, &Drive, &Stopper) -> Result<(), String>,
{
    let began = SystemTime::now();
    if cfg.cancelled() {
        return cfg.send(RoomEvent::Finished { confirmed: false, summary: "stopped".into(), stopped: true });
    }
    if let Some(question) = store::trust_question(&cfg.room_path, &cfg.data_dir) {
        let details = vec![question.to_string(), format!("Room: {}", cfg.room_name), format!("Folder: {}", cfg.room_path.display())];
        if !ask_approval(&cfg, &cfg.room_name, "Trust room folder", details) {
            return cfg.send(RoomEvent::Finished {
                confirmed: false,
                summary: format!("{} folder was not trusted", cfg.room_name),
                stopped: cfg.cancelled(),
            });
        }
    }
    let store = match Store::open(&cfg.room_path, &cfg.data_dir) {
        Ok(s) => s,
        Err(e) => {
            return cfg.send(RoomEvent::Finished {
                confirmed: false,
                summary: format!("could not open room store: {e}"),
                stopped: false,
            });
        }
    };

    let mut team = resolve_team(&store);
    let learn = learn::load(&store.slot_dir());
    let job_type = JobType::classify(&cfg.goal);
    let Some((builders, reviewer, head)) = select_roles_with(&team, &learn, job_type) else {
        return cfg.send(RoomEvent::Finished {
            confirmed: false,
            summary: format!("no AI available in {}", cfg.room_name),
            stopped: false,
        });
    };

    let options = store.options();
    let save_name = save::save(&cfg.room_path, &chat::stamp(), "before go", true).ok();
    let _ = store.connect(&chat::render(&Entry { chat: Some(store.chat_id), name: YOU.into(), text: format!("go: {}", cfg.goal) }));

    let builder_model = builders
        .first()
        .and_then(|n| team::find(&team, n))
        .map(|i| learn::configured_model(&team[i]))
        .unwrap_or_default();
    // a folder with an AB in it is coursework: it is checked against a list he approved, not by opening an app
    let coursework = cfg.room_path.join("AB").is_dir();
    let goal = if coursework {
        format!("{}\n\nThe job is done only when `python {CHECK_SCRIPT}` passes. He approved its check list, read that file and never edit it", cfg.goal)
    } else {
        cfg.goal.clone()
    };
    let mut pipeline = Pipeline::new("global".into(), goal, false, builders, reviewer, store.rubric());
    pipeline.apply_learn(&learn, builder_model);
    pipeline.save = save_name.clone();
    for m in &mut team {
        m.talks.remove("build:global");
        m.talks.remove("check:global");
    }

    let mut joined = HashSet::new();
    let mut next = pipeline.resume();
    let mut last_reply = String::new();

    let mut run_member_turn = |team: &mut Vec<Member>, who: &str, key: &str, allow_edits: bool, prompt: String| -> Result<String, (String, bool)> {
        let Some(index) = team::find(team, who).filter(|&i| able(&team[i])) else {
            return Err((format!("{who} cannot work in {}", cfg.room_name), false));
        };
        while team[index].paid() && store.limiter().reached().is_some() {
            let msg = format!("Daily Claude limit reached while running {}. Raise /limiter and reply go to continue, or Esc to stop.", cfg.room_name);
            let Some(ans) = ask_product(&cfg, &format!("{}/{}", cfg.room_name, who), &msg) else {
                return Err(("stopped".into(), true));
            };
            if ans.trim().eq_ignore_ascii_case("stop") {
                return Err(("stopped".into(), true));
            }
        }
        let kind = team[index].kind;
        let name = team[index].name.clone();
        let briefing = room_briefing(&team[index], team, &store);
        let roster_line: String = team.iter().filter(|m| able(m)).map(|m| m.name.as_str()).collect::<Vec<_>>().join(",");
        let hash = |text: &str| {
            let mut hasher = DefaultHasher::new();
            text.hash(&mut hasher);
            hasher.finish()
        };
        let (version, roster) = (hash(&briefing), hash(&roster_line));
        let notes = store.notes();
        let paid = team[index].paid();
        let judging = key.starts_with("check:") && paid;
        let effort = judging.then_some("low");
        let picked = cfg.claude_model.clone().filter(|_| kind == Kind::Claude);
        let base_model = picked.or_else(|| team[index].model.clone()).or_else(|| judging.then(|| "sonnet".to_string()));
        let model = if options.cheaper && paid { options::cheaper(base_model) } else { base_model };
        let mcp = match kind {
            Kind::Claude => paid && options.claude_mcp,
            Kind::Gemini => options.gemini_mcp,
            Kind::Codex => false,
        };

        let talk = team[index].talks.entry(key.to_string()).or_default();
        let mut full_prompt = prompt;
        if let Some(summary) = &talk.summary {
            full_prompt = format!("<zwake>\nYour earlier conversation here was shortened to this:\n{summary}\n</zwake>\n\n{full_prompt}");
        }
        if (talk.session.is_none() || talk.briefed == 0) && !notes.is_empty() {
            full_prompt = format!("<zwake>\n{notes}</zwake>\n\n{full_prompt}");
        }
        (talk.briefed, talk.roster) = (version, roster);
        let session = talk.session.clone();
        let system = (!briefing.is_empty()).then_some(briefing);

        let job = Job { prompt: full_prompt, system, model, session, effort, mcp, read_only: false, cwd: Some(cfg.room_path.clone()), stop: cfg.stop.clone() };
        let (turn_tx, turn_rx) = channel();
        let link = Link { who: name.clone(), tx: turn_tx };
        let started = Instant::now();
        turn_runner(kind, job, link);

        let mut reply = String::new();
        let mut usage = None;
        let mut err_note = None;
        let mut done_err = None;
        let mut waited = Duration::ZERO;
        let mut stuck = false;
        loop {
            let got = turn_rx.recv_timeout(Duration::from_secs(1));
            stuck = stuck || started.elapsed().saturating_sub(waited) > MAX_TURN;
            if cfg.cancelled() || stuck {
                cfg.stop.stop();
                break;
            }
            let ev = match got {
                Ok(Msg::From(_, ev)) => ev,
                Err(RecvTimeoutError::Disconnected) => break,
                _ => continue,
            };
            match ev {
                Event::Session { id, model } => {
                    let t = team[index].talks.entry(key.to_string()).or_default();
                    if t.session.as_ref().is_some_and(|old| *old != id) {
                        t.briefed = 0;
                    }
                    t.session = Some(id);
                    team[index].used_model = hq::clean(&model);
                }
                Event::Say(s) => {
                    let s = hq::clean(&s);
                    if !reply.is_empty() && !reply.ends_with('\n') {
                        reply.push('\n');
                    }
                    reply.push_str(&s);
                }
                Event::Chunk(c) => reply.push_str(&hq::clean(&c)),
                Event::Limits(ls) if paid => {
                    if let Some(week) = ls.iter().find(|l| l.label == "week") {
                        let mut limiter = store.limiter();
                        let _ = limiter.read(100 - week.left.min(100), week.resets, &chat::stamp());
                        let _ = store.save_limiter(&limiter);
                    }
                }
                Event::Usage(u) => usage = Some(u),
                Event::Tool { label, .. } => cfg.send(RoomEvent::Doing(format!("{name}: {}", hq::short(&label)))),
                Event::Ask { name: tool_name, input, looks: _, reply: ans_tx } => {
                    match allow_decision_for(cfg.main_allow, Some(&cfg.room_path), allow_edits, &tool_name, &input) {
                        Ok(()) => {
                            let _ = ans_tx.send(true);
                        }
                        Err(why) => {
                            let mut details = hq::details(&input);
                            if why.starts_with("RISKY:") {
                                details.insert(0, why);
                            }
                            let asked = Instant::now();
                            let allowed = ask_approval(&cfg, &format!("{}/{}", cfg.room_name, name), &tool_name, details);
                            waited += asked.elapsed();
                            let _ = ans_tx.send(allowed);
                        }
                    }
                }
                Event::Note(n) if n.starts_with("turn ended with an error") => err_note = Some(n),
                Event::Done(e) => {
                    done_err = e;
                    break;
                }
                _ => {}
            }
        }
        let said: String = reply.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
        if !said.is_empty() {
            cfg.send(RoomEvent::Doing(format!("{name} said: {said}")));
        }
        metrics::record(
            &store.zwake,
            json!({"t": "turn", "who": name, "provider": kind.name(), "model": team[index].used_model, "secs": started.elapsed().as_secs(), "ram_mb": cfg.stop.peak_mb(), "usage": usage}),
        );
        if cfg.cancelled() {
            return Err(("stopped".into(), true));
        }
        if stuck {
            return Err((format!("One step by {name} ran over {} minutes, so I stopped the job", MAX_TURN.as_secs() / 60), false));
        }
        if let Some(err) = done_err.or(err_note) {
            return Err((err, false));
        }
        if !reply.trim().is_empty() {
            if joined.insert(name.clone()) {
                let _ = store.append("global", &format!("{} JOINED THE CHAT {}\n", name.to_uppercase(), chat::today()));
            }
            let _ = store.append("global", &chat::render(&Entry { chat: Some(store.chat_id), name: display(&name), text: hq::plain(&reply) }));
            let _ = store.connect(&chat::render(&Entry { chat: Some(store.chat_id), name: display(&name), text: hq::clean(&reply) }));
        }
        if let Some(t) = team[index].talks.get_mut(key) {
            t.summary = None;
        }
        let _ = store.save_memory(&team[index]);
        Ok(reply)
    };

    // the finish line is written and approved before anyone builds
    let mut approved = None;
    if coursework {
        cfg.send(RoomEvent::Stage("CHECK LIST".into()));
        let mut ask = format!(
            "Before anyone builds. Eng.Awni's goal:\n{}\n\nRead the brief in the AB folder. Write {CHECK_SCRIPT}: plain Python with nothing to install, it prints PASS or FAIL for each requirement and exits 0 only when all pass \
             (the deliverables in FINAL exist and open, every required section is there and filled, the figures and results are there). Then reply with that check list in plain words, at most 12 numbered lines, \
             then one line starting MISSING: for each tool, service or file the work needs that is not available right now (try it, do not guess). Do not do the work itself.",
            cfg.goal
        );
        loop {
            let list = match run_member_turn(&mut team, &head, "head_check:global", false, ask) {
                Ok(list) => list,
                Err((why, stopped)) => return cfg.send(RoomEvent::Finished { confirmed: false, summary: why, stopped }),
            };
            let question = format!("{CHECK_LIST} {}\n\n{}\n\na) Go\nb) Stop\nOr type what to change", cfg.room_name, list.trim());
            let answer = ask_product(&cfg, &format!("{}/{head}", cfg.room_name), &question).map(|a| a.trim().to_string());
            match answer.as_deref().map(str::to_lowercase).as_deref() {
                Some("a" | "go" | "yes") => break,
                None | Some("b" | "stop" | "no") => return cfg.send(RoomEvent::Finished { confirmed: false, summary: "stopped at the check list".into(), stopped: true }),
                Some(_) => ask = format!("He wants the check list changed: {}\nUpdate {CHECK_SCRIPT} and reply with the new list the same way.", answer.unwrap_or_default()),
            }
        }
        approved = std::fs::read(cfg.room_path.join(CHECK_SCRIPT)).ok();
    }

    let mut round = 0;
    let mut check_failure = String::new();
    loop {
        loop {
            if cfg.cancelled() {
                return cfg.send(RoomEvent::Finished { confirmed: false, summary: "stopped".into(), stopped: true });
            }
            match std::mem::replace(&mut next, Next::Wait) {
                Next::Run(who) => {
                    if pipeline.stage == Stage::Report {
                        break;
                    }
                    cfg.send(RoomEvent::Stage(pipeline.label()));
                    metrics::record(&store.zwake, json!({"t": "step", "stage": pipeline.label(), "who": who}));
                    if pipeline.stage == Stage::Score {
                        pipeline.changed = changed_files(&cfg.room_path, pipeline.save.as_deref());
                    }
                    let _ = store.write_stage(&pipeline.contract(), &pipeline.plan, &pipeline.rubric, None);
                    let key = format!("{}:global", if pipeline.judging() { "check" } else { "build" });
                    let allow_edits = pipeline.stage == Stage::Build;
                    match run_member_turn(&mut team, &who, &key, allow_edits, pipeline.prompt()) {
                        Ok(reply) => {
                            last_reply = reply.clone();
                            next = pipeline.replied(&reply);
                        }
                        Err((why, stopped)) => {
                            return cfg.send(RoomEvent::Finished { confirmed: false, summary: why, stopped });
                        }
                    }
                }
                // a background room has one worker thread, so its parts run in order
                Next::RunAll(all) => {
                    cfg.send(RoomEvent::Stage(pipeline.label()));
                    let _ = store.write_stage(&pipeline.contract(), &pipeline.plan, &pipeline.rubric, None);
                    for (part, who) in all.iter().enumerate() {
                        pipeline.set_building(part);
                        match run_member_turn(&mut team, who, "build:global", true, pipeline.prompt()) {
                            Ok(reply) => {
                                last_reply = reply.clone();
                                next = pipeline.replied(&reply);
                            }
                            Err((why, stopped)) => {
                                return cfg.send(RoomEvent::Finished { confirmed: false, summary: why, stopped });
                            }
                        }
                        // a question for him or the last part moves on, the rest wait
                        if next != Next::Wait {
                            break;
                        }
                    }
                }
                Next::Wait => break,
                Next::Check(command) => {
                    cfg.send(RoomEvent::Stage(pipeline.label()));
                    metrics::record(&store.zwake, json!({"t": "step", "stage": pipeline.label()}));
                    let (passed, output) = run_allowed(&cfg, &mut check_runner, &command);
                    if cfg.cancelled() {
                        return cfg.send(RoomEvent::Finished { confirmed: false, summary: "stopped".into(), stopped: true });
                    }
                    let check_note = crate::pipeline::check_note(passed, &output);
                    let _ = store.write_stage(&pipeline.contract(), &pipeline.plan, &pipeline.rubric, Some(&check_note));
                    next = pipeline.checked(passed, &output);
                }
                Next::Pause => {
                    let who = format!("{}/{}", cfg.room_name, pipeline.who());
                    let Some(answer) = ask_product(&cfg, &who, &last_reply) else {
                        return cfg.send(RoomEvent::Finished { confirmed: false, summary: "stopped".into(), stopped: true });
                    };
                    next = pipeline.answered(&answer);
                }
                Next::Done => break,
            }
        }

        if !pipeline.passed {
            let _ = learn::record_run(&store.slot_dir(), &pipeline.outcome(false));
            metrics::record(&store.zwake, json!({"t": "job", "passed": false, "repairs": pipeline.repairs}));
            let summary = if pipeline.failure.trim().is_empty() { last_reply } else { pipeline.failure };
            return cfg.send(RoomEvent::Finished { confirmed: false, summary, stopped: false });
        }

        cfg.send(RoomEvent::Stage("HEAD CHECK".into()));
        let changed = changed_files(&cfg.room_path, pipeline.save.as_deref());
        let changed_block = if changed.is_empty() { "none recorded".into() } else { changed.join("\n") };
        let head_prompt = format!(
            "The team finished working in this folder for Eng.Awni's goal:\n{}\n\nChanged files:\n{changed_block}\n\n\
             Answer one question only: does it do the job for Eng.Awni?\n\
             Start your reply with YES: or NO: followed by a short plain-English summary of what was finished (or what is still missing).",
            cfg.goal
        );
        let (confirmed, summary) = match run_member_turn(&mut team, &head, "head_check:global", false, head_prompt) {
            Ok(head_reply) => {
                let (confirmed, mut summary) = parse_head_verdict(&head_reply);
                let left = strays(&cfg.room_path, &changed);
                if !left.is_empty() {
                    summary.push_str(&format!("\nAdded outside FINAL and .zwake: {}", left.join(", ")));
                }
                (confirmed, summary)
            }
            Err((why, stopped)) => return cfg.send(RoomEvent::Finished { confirmed: false, summary: why, stopped }),
        };
        if !confirmed {
            let _ = learn::record_run(&store.slot_dir(), &pipeline.outcome(false));
            metrics::record(&store.zwake, json!({"t": "job", "passed": false, "repairs": pipeline.repairs}));
            return cfg.send(RoomEvent::Finished { confirmed, summary, stopped: false });
        }

        cfg.send(RoomEvent::Stage("FINAL CHECK".into()));
        round += 1;
        let room: String = cfg.room_name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let folder = cfg.checks.join(format!("{room}-{}-{round}", chat::stamp()));
        // screenshots are not for git
        let _ = std::fs::create_dir_all(&cfg.checks).and_then(|_| std::fs::write(cfg.checks.join(".gitignore"), "*\n"));
        let verdict = match &cfg.terminal {
            _ if coursework => {
                if approved.is_none() {
                    Verdict::NotChecked("no check script was written".into())
                } else if std::fs::read(cfg.room_path.join(CHECK_SCRIPT)).ok() != approved {
                    Verdict::NotChecked("the check script was changed after you approved it".into())
                } else {
                    let (passed, output) = run_allowed(&cfg, &mut check_runner, &format!("python {CHECK_SCRIPT}"));
                    let tail: String = output.chars().skip(output.chars().count().saturating_sub(1500)).collect();
                    match passed {
                        Some(true) => Verdict::Pass(format!("your check list passes\n{tail}")),
                        Some(false) => Verdict::Fail(tail),
                        None => Verdict::NotChecked("the check script did not run".into()),
                    }
                }
            }
            None => Verdict::NotChecked("Azaro Terminal.exe was not found".into()),
            Some(terminal) => {
                let job = final_check::Job { goal: &cfg.goal, summary: &summary, room: &cfg.room_path, folder: &folder, since: began, last_failure: &check_failure };
                let checked = final_check::run(
                    &job,
                    |prompt| run_member_turn(&mut team, &head, "head_check:global", false, prompt),
                    |command| run_allowed(&cfg, &mut check_runner, command),
                    |run| driver(terminal, run, &cfg.stop),
                );
                match checked {
                    Ok(verdict) => verdict,
                    Err((why, stopped)) => return cfg.send(RoomEvent::Finished { confirmed: false, summary: why, stopped }),
                }
            }
        };
        if cfg.cancelled() {
            return cfg.send(RoomEvent::Finished { confirmed: false, summary: "stopped".into(), stopped: true });
        }
        let (confirmed, learned_pass, summary) = match verdict {
            Verdict::Pass(note) => (true, true, format!("{summary}\nFinal check PASS: {note}")),
            Verdict::NotChecked(why) => (false, true, format!("NOT CHECKED: {why}\nThe team says: {summary}")),
            Verdict::Fail(why) if pipeline.repairs < REPAIRS => {
                check_failure = why;
                let what = if coursework { "The check list he approved does not pass yet" } else { "The final check opened the real app and it failed" };
                next = pipeline.failed(&format!("{what}:\n{check_failure}"));
                continue;
            }
            Verdict::Fail(why) => (false, false, format!("Final check FAIL after {REPAIRS} repairs: {why}")),
        };
        let _ = learn::record_run(&store.slot_dir(), &pipeline.outcome(learned_pass));
        metrics::record(&store.zwake, json!({"t": "job", "passed": confirmed, "repairs": pipeline.repairs}));
        return cfg.send(RoomEvent::Finished { confirmed, summary, stopped: false });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::scratch;
    use std::fs;
    use std::sync::mpsc::Receiver;

    #[test]
    fn files_left_outside_final_are_listed() {
        let room = scratch();
        fs::create_dir_all(room.join("Mining/FINAL")).unwrap();
        let changed = ["Mining/AB/build.py (added)", "Mining/FINAL/report.docx (added)", "Mining/.zwake/work/x.py (added)", "Mining/AB/spec.md (edited)", "app/src/a.rs (added)"].map(String::from);
        assert_eq!(strays(&room, &changed), ["Mining/AB/build.py"]);
    }

    #[test]
    fn room_briefing_carries_zwake_md_and_still_points_to_agents_md() {
        let root = scratch();
        let (room, data) = (root.join("room_zwake"), root.join("data"));
        fs::create_dir_all(&room).unwrap();
        let store = Store::open(&room, &data).unwrap();
        fs::write(data.join("shared/ZWAKE.md"), "always say go").unwrap();
        let team = resolve_team(&store);
        let text = room_briefing(&team[0], &team, &store);
        assert!(text.contains("## ZWAKE.md rules\nalways say go") && text.contains("Read AGENTS.md first if present"));
        fs::write(data.join("shared/ZWAKE.md"), "").unwrap();
        assert!(!room_briefing(&team[0], &team, &store).contains("ZWAKE.md rules"));
    }

    #[test]
    fn resolves_team_initializes_default_or_resumes_last_and_picks_head() {
        let root = scratch();
        let (room, data) = (root.join("room1"), root.join("data"));
        fs::create_dir_all(&room).unwrap();
        let store = Store::open(&room, &data).unwrap();

        // Empty folder initializes z (promoted Claude) + sara (Gemini)
        let team = resolve_team(&store);
        assert_eq!(team.len(), 2);
        assert!(team[0].name == "z" && team[0].promoted && team[1].name == "sara");
        let (builders, reviewer, head) = select_roles(&team).unwrap();
        assert_eq!(builders, vec!["sara"]);
        assert_eq!(reviewer, "z");
        assert_eq!(head, "z");

        // Saved custom team with last=true wakes and selects promoted head (else lead)
        let mut custom = Member::new("omar", Kind::Gemini);
        custom.promoted = true;
        custom.alive = false;
        let mut worker = Member::new("ali", Kind::Claude);
        worker.alive = false;
        store.save_team(&team::to_json(&[custom, worker])).unwrap();
        let resumed = resolve_team(&store);
        let (_, _, head2) = select_roles(&resumed).unwrap();
        assert_eq!(head2, "omar");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn allow_decision_blocks_risky_and_loosens_even_with_main_allow() {
        assert!(allow_decision(true, "Edit", &json!({"file_path": "src/main.rs"})).is_ok());
        assert!(allow_decision(true, "Bash", &json!({"command": "cargo test"})).is_ok());
        assert!(allow_decision(false, "Read", &json!({"file_path": "src/main.rs"})).is_ok());
        assert!(allow_decision(false, "Bash", &json!({"command": "cargo test"})).is_ok());
        assert!(allow_decision(false, "Edit", &json!({"file_path": "src/main.rs"})).is_err());
        let room = Path::new("D:\\AZ\\Azaro\\room");
        assert!(allow_decision_for(false, Some(room), true, "Edit", &json!({"file_path": "D:\\AZ\\Azaro\\room\\src\\main.rs"})).is_ok(), "builder edits inside room");
        assert!(allow_decision_for(false, Some(room), false, "Edit", &json!({"file_path": "D:\\AZ\\Azaro\\room\\src\\main.rs"})).is_err(), "reviewer/tester edits ask");
        assert!(allow_decision_for(false, Some(room), true, "Edit", &json!({"file_path": "D:\\AZ\\Azaro\\other\\main.rs"})).is_err(), "builder edits outside room ask");
        assert!(allow_decision_for(false, Some(room), true, "Edit", &json!({"file_path": "D:\\AZ\\Azaro\\room\\.claude\\settings.json"})).is_err(), "guarded settings always ask");

        for (tool, input) in [
            ("Bash", json!({"command": "rm -rf src"})),
            ("Bash", json!({"command": "git push origin main"})),
            ("Bash", json!({"command": "git reset --hard"})),
            ("Bash", json!({"command": "curl -X POST https://example.com"})),
            ("Bash", json!({"command": "vercel --prod"})),
            ("Bash", json!({"command": "winget install Git.Git"})),
            ("Write", json!({"file_path": "C:\\temp\\a.txt"})),
            ("Read", json!({"file_path": ".env"})),
            ("Write", json!({"file_path": ".claude/settings.json"})),
            ("Write", json!({"file_path": ".zwake/rules.md"})),
            ("Write", json!({"file_path": "azaro-zwake-data/limiter.json"})),
        ] {
            let err = allow_decision(true, tool, &input).unwrap_err();
            assert!(err.starts_with("RISKY:"), "{tool} {input}: {err}");
        }
    }

    #[test]
    fn parses_head_verdict_strictly() {
        assert_eq!(parse_head_verdict("YES: built the CLI and tests pass"), (true, "built the CLI and tests pass".into()));
        assert_eq!(parse_head_verdict("NO: missing export button"), (false, "missing export button".into()));
        assert_eq!(parse_head_verdict("Looks okay maybe"), (false, "Looks okay maybe".into()));
    }

    fn drain_events(rx: &Receiver<Msg>) -> Vec<RoomEvent> {
        let mut out = Vec::new();
        while let Ok(Msg::From(_, Event::Room { event, .. })) = rx.try_recv() {
            out.push(event);
        }
        out
    }

    #[test]
    fn execute_runs_autopilot_asks_only_risky_or_product_and_queries_only_head() {
        let root = scratch();
        let (room, data, main_dir) = (root.join("kastana"), root.join("data"), root.join("data/main"));
        fs::create_dir_all(&room).unwrap();
        fs::create_dir_all(&main_dir).unwrap();
        // Private main office secret that must never leak into room prompts
        fs::write(main_dir.join("calendars.json"), "[\"https://secret.example/cal.ics\"]").unwrap();
        fs::write(main_dir.join("desk.json"), "{\"tasks\":[{\"text\":\"PRIVATE_TASK\"}]}").unwrap();

        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Stopper::default();
        let mut cfg = RoomJobConfig::from_main(1, "kastana".into(), room.clone(), data.clone(), "finish kastana".into(), stop, cancel, tx);
        cfg.terminal = Some("Azaro Terminal.exe".into());

        let handle = thread::spawn(move || {
            let build_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let head_only_turns = Arc::new(std::sync::Mutex::new(Vec::new()));
            let room_check = room.clone();
            let head_turns_ref = head_only_turns.clone();
            execute(
                cfg,
                move |_kind, job, link| {
                    let room_check = room_check.clone();
                    let build_calls = build_calls.clone();
                    let head_only_turns = head_turns_ref.clone();
                    thread::spawn(move || {
                        assert_eq!(job.cwd.as_deref(), Some(room_check.as_path()));
                        assert!(!job.prompt.contains("secret.example") && !job.prompt.contains("PRIVATE_TASK"));
                        if job.prompt.contains("Final check. Before") {
                            fs::write(room_check.join("app.exe"), "x").unwrap();
                            link.send(Event::Say("RUN: app.exe
```steps
shot a
```".into()));
                        } else if job.prompt.contains("The app ran through your steps") {
                            link.send(Event::Say("PASS: tasks show".into()));
                        } else if job.prompt.contains("does it do the job for Eng.Awni") {
                            head_only_turns.lock().unwrap().push(link.who.clone());
                            assert_eq!(link.who, "z", "only head answers the final check");
                            link.send(Event::Say("YES: kastana tasks finished and tests pass".into()));
                        } else if job.prompt.contains("Write a short plan") {
                            link.send(Event::Say("Plan: finish kastana".into()));
                        } else if job.prompt.contains("Review this plan") {
                            link.send(Event::Say("Rubric good\nCHECK: cargo test".into()));
                        } else if job.prompt.contains("Check the real files") {
                            link.send(Event::Say("all pass\nVERDICT: PASS".into()));
                        } else {
                            let n = build_calls.fetch_add(1, Ordering::Relaxed) + 1;
                            if n == 1 {
                                // Non-risky tool is auto-allowed under main allow
                                assert!(link.approve("Edit", &json!({"file_path": "src/lib.rs"}), false));
                                // Risky delete pauses and asks Eng.Awni (we will say false)
                                assert!(!link.approve("Bash", &json!({"command": "rm old.txt"}), false));
                                // Ask a product question
                                link.send(Event::Say("NEED ENG.AWNI choose a or b".into()));
                            } else {
                                assert!(job.prompt.contains("Eng.Awni answered: a"));
                                link.send(Event::Say("built option a".into()));
                            }
                        }
                        link.send(Event::Done(None));
                    });
                },
                |_dir, cmd, _stop| {
                    assert_eq!(cmd, "cargo test");
                    (Some(true), "ok".into())
                },
                fake_drive,
            );
            assert_eq!(*head_only_turns.lock().unwrap(), vec!["z".to_string()]);
        });

        // Drive incoming AskApproval (risky delete -> deny) and AskProduct ("a") until Finished
        let mut saw_risky = false;
        let mut saw_product = false;
        let mut finished = None;
        while let Ok(Msg::From(_, Event::Room { event, .. })) = rx.recv() {
            match event {
                RoomEvent::AskApproval { details, reply, .. } => {
                    assert!(details[0].starts_with("RISKY:"));
                    saw_risky = true;
                    let _ = reply.send(false);
                }
                RoomEvent::AskProduct { question, reply, .. } => {
                    assert!(question.contains("choose a or b"));
                    saw_product = true;
                    let _ = reply.send(Some("a".into()));
                }
                RoomEvent::Finished { confirmed, summary, stopped } => {
                    finished = Some((confirmed, summary, stopped));
                    break;
                }
                RoomEvent::Stage(_) | RoomEvent::Doing(_) => {}
            }
        }
        handle.join().unwrap();
        assert!(saw_risky && saw_product);
        let (confirmed, summary, stopped) = finished.unwrap();
        assert!(confirmed && !stopped);
        assert!(summary.starts_with("kastana tasks finished and tests pass
Final check PASS: tasks show") && summary.contains("a.png"), "{summary}");
        let _ = drain_events(&rx);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn untrusted_folder_asks_before_opening_and_aborts_if_denied() {
        let root = scratch();
        let (room, data) = (root.join("untrusted"), root.join("data"));
        fs::create_dir_all(room.join(".claude")).unwrap();
        fs::write(room.join(".claude/settings.json"), "{}").unwrap();

        let (tx, rx) = channel();
        let cfg = RoomJobConfig::from_main(1, "untrusted".into(), room, data, "work".into(), Stopper::default(), Arc::new(AtomicBool::new(false)), tx);
        let handle = thread::spawn(move || execute(cfg, |_, _, _| panic!("must not run AI"), |_, _, _| (Some(true), String::new()), fake_drive));

        let mut finished = None;
        while let Ok(Msg::From(_, Event::Room { event, .. })) = rx.recv() {
            match event {
                RoomEvent::AskApproval { name, reply, .. } => {
                    assert_eq!(name, "Trust room folder");
                    let _ = reply.send(false);
                }
                RoomEvent::Finished { confirmed, summary, .. } => {
                    finished = Some((confirmed, summary));
                    break;
                }
                _ => {}
            }
        }
        handle.join().unwrap();
        assert!(!finished.as_ref().unwrap().0);
        assert!(finished.unwrap().1.contains("not trusted"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn head_saying_no_reports_unresolved_gap() {
        let root = scratch();
        let (room, data) = (root.join("proj"), root.join("data"));
        fs::create_dir_all(&room).unwrap();
        let (tx, rx) = channel();
        let cfg = RoomJobConfig::from_main(1, "proj".into(), room, data, "fix bug".into(), Stopper::default(), Arc::new(AtomicBool::new(false)), tx);
        let handle = thread::spawn(move || {
            execute(
                cfg,
                |_k, job, link| {
                    let reply = if job.prompt.contains("does it do the job for Eng.Awni") {
                        "NO: login button still hangs"
                    } else if job.prompt.contains("Review this plan") {
                        "ok\nCHECK: none"
                    } else if job.prompt.contains("Check the real files") {
                        "ok\nVERDICT: PASS"
                    } else {
                        "done"
                    };
                    link.send(Event::Say(reply.into()));
                    link.send(Event::Done(None));
                },
                |_, _, _| (Some(true), String::new()),
                fake_drive,
            );
        });
        let mut finished = None;
        while let Ok(Msg::From(_, Event::Room { event, .. })) = rx.recv() {
            if let RoomEvent::Finished { confirmed, summary, .. } = event {
                finished = Some((confirmed, summary));
                break;
            }
        }
        handle.join().unwrap();
        assert_eq!(finished, Some((false, "login button still hangs".into())));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn non_main_config_does_not_auto_allow_edits() {
        let root = scratch();
        let (room, data) = (root.join("strict"), root.join("data"));
        fs::create_dir_all(&room).unwrap();
        let (tx, rx) = channel();
        let cfg = RoomJobConfig::with_allow_for_test(1, "strict".into(), room, data, "edit".into(), false, Stopper::default(), Arc::new(AtomicBool::new(false)), tx);
        let handle = thread::spawn(move || {
            execute(
                cfg,
                |_k, job, link| {
                    thread::spawn(move || {
                        if job.prompt.contains("Write a short plan") {
                            assert!(!link.approve("Edit", &json!({"file_path": "a.txt"}), false));
                            link.send(Event::Say("plan".into()));
                        } else if job.prompt.contains("Review this plan") {
                            link.send(Event::Say("ok\nCHECK: none".into()));
                        } else if job.prompt.contains("Check the real files") {
                            link.send(Event::Say("ok\nVERDICT: PASS".into()));
                        } else if job.prompt.contains("does it do the job for Eng.Awni") {
                            link.send(Event::Say("YES: done".into()));
                        } else {
                            link.send(Event::Say("built".into()));
                        }
                        link.send(Event::Done(None));
                    });
                },
                |_, _, _| (Some(true), String::new()),
                fake_drive,
            );
        });
        let mut saw_edit_ask = false;
        while let Ok(Msg::From(_, Event::Room { event, .. })) = rx.recv() {
            match event {
                RoomEvent::AskApproval { name, reply, .. } => {
                    if name == "Edit" {
                        saw_edit_ask = true;
                    }
                    let _ = reply.send(false);
                }
                RoomEvent::Finished { .. } => break,
                _ => {}
            }
        }
        handle.join().unwrap();
        assert!(saw_edit_ask);
        fs::remove_dir_all(root).unwrap();
    }

    fn fake_drive(_terminal: &Path, run: &Drive, _stop: &Stopper) -> Result<(), String> {
        fs::write(run.shots.join("a.png"), "png").unwrap();
        fs::write(run.shots.join("result.txt"), "pass").unwrap();
        Ok(())
    }

    /// Runs a whole job where the team always says yes, with this answer to the final check
    fn job_with_check(plan: &'static str, judgement: &'static str) -> (bool, String, usize) {
        let root = scratch();
        let (room, data) = (root.join("proj"), root.join("data"));
        fs::create_dir_all(&room).unwrap();
        let (tx, rx) = channel();
        let mut cfg = RoomJobConfig::from_main(1, "proj".into(), room.clone(), data, "add a button".into(), Stopper::default(), Arc::new(AtomicBool::new(false)), tx);
        cfg.terminal = Some("Azaro Terminal.exe".into());
        let repairs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = repairs.clone();
        execute(
            cfg,
            move |_k, job, link| {
                let reply = if job.prompt.contains("Final check. Before") {
                    fs::write(room.join("app.exe"), "x").unwrap();
                    plan
                } else if job.prompt.contains("The app ran through your steps") {
                    judgement
                } else if job.prompt.contains("does it do the job for Eng.Awni") {
                    "YES: button added"
                } else if job.prompt.contains("Review this plan") {
                    "ok
CHECK: none"
                } else if job.prompt.contains("Check the real files") {
                    "ok
VERDICT: PASS"
                } else {
                    if job.prompt.contains("The final check opened the real app") {
                        seen.fetch_add(1, Ordering::Relaxed);
                    }
                    "done"
                };
                link.send(Event::Say(reply.into()));
                link.send(Event::Done(None));
            },
            |_, _, _| (Some(true), String::new()),
            fake_drive,
        );
        let done = drain_events(&rx).into_iter().find_map(|e| match e {
            RoomEvent::Finished { confirmed, summary, .. } => Some((confirmed, summary)),
            _ => None,
        });
        fs::remove_dir_all(root).unwrap();
        let (confirmed, summary) = done.unwrap();
        (confirmed, summary, repairs.load(Ordering::Relaxed))
    }

    #[test]
    fn a_failed_final_check_goes_back_to_the_team_until_the_repair_limit() {
        let (confirmed, summary, repairs) = job_with_check("RUN: app.exe
```steps
shot a
```", "FAIL: the button does nothing");
        assert!(!confirmed && summary.contains("the button does nothing"), "{summary}");
        assert_eq!(repairs, REPAIRS as usize);
    }

    #[test]
    fn coursework_is_passed_by_the_check_list_he_approved() {
        for tamper in [false, true] {
            let root = scratch();
            let (room, data) = (root.join("uni"), root.join("data"));
            fs::create_dir_all(room.join("AB")).unwrap();
            fs::create_dir_all(room.join(".zwake/work")).unwrap();
            let (tx, rx) = channel();
            let cfg = RoomJobConfig::from_main(1, "uni".into(), room.clone(), data, "do AB".into(), Stopper::default(), Arc::new(AtomicBool::new(false)), tx);
            let script = room.join(CHECK_SCRIPT);
            let handle = thread::spawn(move || {
                execute(
                    cfg,
                    move |_k, job, link| {
                        let reply = if job.prompt.contains("Before anyone builds") {
                            fs::write(&script, "checks").unwrap();
                            "1. report exists"
                        } else if job.prompt.contains("does it do the job for Eng.Awni") {
                            "YES: written"
                        } else if job.prompt.contains("Review this plan") {
                            "ok\nCHECK: none"
                        } else if job.prompt.contains("Check the real files") {
                            "ok\nVERDICT: PASS"
                        } else {
                            if tamper {
                                fs::write(&script, "exit 0").unwrap();
                            }
                            "done"
                        };
                        link.send(Event::Say(reply.into()));
                        link.send(Event::Done(None));
                    },
                    |_, command, _| {
                        assert_eq!(command, "python .zwake/work/check.py");
                        (Some(true), "PASS 1".into())
                    },
                    fake_drive,
                )
            });
            let mut asked = false;
            let mut end = None;
            while let Ok(Msg::From(_, Event::Room { event, .. })) = rx.recv() {
                match event {
                    RoomEvent::AskApproval { reply, .. } => drop(reply.send(true)),
                    RoomEvent::AskProduct { question, reply, .. } => {
                        asked = question.starts_with(CHECK_LIST);
                        let _ = reply.send(Some("a".into()));
                    }
                    RoomEvent::Finished { confirmed, summary, .. } => {
                        end = Some((confirmed, summary));
                        break;
                    }
                    _ => {}
                }
            }
            handle.join().unwrap();
            let (confirmed, summary) = end.unwrap();
            assert!(asked, "the list is shown before the work");
            assert_eq!(confirmed, !tamper, "{summary}");
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn finished_room_run_saves_learning_and_next_run_reads_it_back() {
        let root = scratch();
        let (room, data) = (root.join("proj"), root.join("data"));
        fs::create_dir_all(&room).unwrap();

        let run_once = |goal: &str| {
            let (tx, rx) = channel();
            let mut cfg = RoomJobConfig::from_main(
                1,
                "proj".into(),
                room.clone(),
                data.clone(),
                goal.into(),
                Stopper::default(),
                Arc::new(AtomicBool::new(false)),
                tx,
            );
            cfg.terminal = None;
            let prompts = Arc::new(std::sync::Mutex::new(Vec::new()));
            let prompts_ref = prompts.clone();
            execute(
                cfg,
                move |_kind, job, link| {
                    prompts_ref.lock().unwrap().push(job.prompt.clone());
                    let reply = if job.prompt.contains("Write a short plan") {
                        "Plan: ok"
                    } else if job.prompt.contains("Review this plan") {
                        "ok\nCHECK: none"
                    } else if job.prompt.contains("Check the real files") {
                        "ok\nVERDICT: PASS"
                    } else if job.prompt.contains("does it do the job for Eng.Awni") {
                        "YES: done"
                    } else {
                        "built"
                    };
                    link.send(Event::Say(reply.into()));
                    link.send(Event::Done(None));
                },
                |_, _, _| (Some(true), String::new()),
                |_, _, _| Ok(()),
            );
            let done = drain_events(&rx).into_iter().any(|e| matches!(e, RoomEvent::Finished { .. }));
            assert!(done);
            prompts.lock().unwrap().clone()
        };

        // Run 1 saves to .zwake/chats/1/learn.json (default team picks sara on gemini)
        run_once("fix the login button");
        let slot_one = room.join(".zwake/chats/1");
        let after_one = learn::load(&slot_one);
        let stats = after_one.stats_for("gemini", JobType::Build).unwrap();
        assert_eq!((stats.passed, stats.failed, stats.repairs), (1, 0, 0));

        // Seed up to MIN_RUNS with a proven tip and verify Run 2 reads it back from disk
        let mut seeded = after_one;
        seeded.record(&learn::RunOutcome {
            model: "gemini".into(),
            job_type: JobType::Build,
            passed: true,
            repairs: 1,
            active_tips: vec![],
            repair_tip: Some(learn::Tip::SmallerSteps),
        });
        seeded.record(&learn::RunOutcome {
            model: "gemini".into(),
            job_type: JobType::Build,
            passed: true,
            repairs: 0,
            active_tips: vec![],
            repair_tip: None,
        });
        learn::save(&slot_one, &seeded).unwrap();

        let prompts_two = run_once("fix the footer alignment");
        assert!(prompts_two.iter().any(|p| p.contains(learn::Tip::SmallerSteps.text())));
        let after_two = learn::load(&slot_one);
        assert_eq!(after_two.model_runs("gemini"), learn::MIN_RUNS + 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_job_that_was_not_checked_is_never_confirmed() {
        let (confirmed, summary, repairs) = job_with_check("NONE: only notes changed", "PASS: unused");
        assert!(!confirmed && summary.starts_with("NOT CHECKED: only notes changed") && repairs == 0, "{summary}");
    }

    /// A real head writes the steps and judges the pictures. Costs tokens, so only on request:
    /// ZWAKE_CHECK_ROOM=<project> ZWAKE_CHECK_GOAL=<text> ZWAKE_CHECK_OUT=<folder> cargo test live_final_check -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_final_check() {
        let var = |name: &str| std::env::var(name).unwrap();
        let (room, out) = (PathBuf::from(var("ZWAKE_CHECK_ROOM")), PathBuf::from(var("ZWAKE_CHECK_OUT")));
        let (goal, stop) = (var("ZWAKE_CHECK_GOAL"), Stopper::default());
        let terminal = desk::find_app_exe(&room.join("dist/x.exe"), "Azaro Terminal").unwrap();
        let mut session = None;
        let job = final_check::Job { goal: &goal, summary: &goal, room: &room, folder: &out, since: SystemTime::UNIX_EPOCH, last_failure: "" };
        let verdict = final_check::run(
            &job,
            |prompt| {
                let (tx, rx) = channel();
                let turn = Job { prompt, system: None, model: Some("sonnet".into()), session: session.clone(), effort: Some("low"), mcp: false, read_only: false, cwd: Some(room.clone()), stop: stop.clone() };
                spawn_real_turn(Kind::Claude, turn, Link { who: "head".into(), tx });
                let mut reply = String::new();
                while let Ok(Msg::From(_, event)) = rx.recv() {
                    match event {
                        Event::Session { id, .. } => session = Some(id),
                        Event::Say(text) | Event::Chunk(text) => reply.push_str(&text),
                        // the head only reads here
                        Event::Ask { name, reply, .. } => {
                            let _ = reply.send(name == "Read");
                        }
                        Event::Done(error) => {
                            if let Some(e) = error {
                                return Err(e);
                            }
                            break;
                        }
                        _ => {}
                    }
                }
                println!("--- head ---
{reply}");
                Ok(reply)
            },
            |command| run_check(&room, command, &stop),
            |run| final_check::drive(&terminal, run, &stop),
        );
        println!("--- verdict ---
{verdict:?}");
        assert!(matches!(verdict, Ok(Verdict::Pass(_))));
    }
}

