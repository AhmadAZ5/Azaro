// The Foreman's engine: one folder, one sentence, one cheap agent per sub folder, all at once.
// Code owns the order, the tries and the source check. Models only read, write their answer and judge.
use crate::foreman::{Foreman, MAX_SUB_TRIES};
use crate::registry;
use serde_json::{Value, json};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// More than this at once burns a day's limit in one go
pub const MAX_AGENTS: usize = 3;

#[derive(Clone, Debug)]
pub struct Spec {
    pub folder: PathBuf,
    pub goal: String,
    /// sub folder names, one agent each
    pub subjects: Vec<String>,
    pub cheap: String,
    pub foreman: String,
}

/// One model call: (model, prompt, folder it may read). Real agents and test fakes both fit
pub type Runner = Arc<dyn Fn(&str, &str, &Path) -> Result<String, String> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct Result1 {
    pub subject: String,
    pub passed: bool,
    pub tries: u32,
    pub by_foreman: bool,
    pub text: String,
    pub problem: String,
}

/// Sub folders that hold something, in name order, hidden ones left out
pub fn subjects_of(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir() && fs::read_dir(e.path()).is_ok_and(|mut d| d.next().is_some()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    found.sort();
    found
}

/// One agent per sub folder, or one for the whole of a folder that only has files
pub fn parts_of(folder: &Path) -> Vec<String> {
    let found = subjects_of(folder);
    let has_file = || fs::read_dir(folder).is_ok_and(|d| d.flatten().any(|e| e.path().is_file()));
    if found.is_empty() && has_file() { vec![".".into()] } else { found }
}

fn is_plain(file: &str) -> bool {
    let ext = Path::new(file).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    ["md", "txt", "csv", "py", "rs", "json"].contains(&ext.as_str())
}

/// Sources in PDF, Word and other files: the file exists, the words were not read by code
pub fn unread_quotes(answer: &str) -> usize {
    answer.lines().filter_map(|l| l.trim().trim_start_matches(['-', '*', ' ']).strip_prefix("SOURCE:")).filter(|r| !is_plain(r.split('|').next().unwrap_or("").trim().trim_matches(['`', '"']))).count()
}

/// Every answer must name its sources as `SOURCE: <file> | QUOTE: <words>`. The file must be inside the
/// folder, and for plain text the words must really be in it. An agent can't talk its way past this
pub fn check_sources(answer: &str, folder: &Path) -> Result<usize, String> {
    let Ok(root) = fs::canonicalize(folder) else { return Err("the folder is gone".into()) };
    let mut count = 0;
    for line in answer.lines() {
        let Some(rest) = line.trim().trim_start_matches(['-', '*', ' ']).strip_prefix("SOURCE:") else { continue };
        let (file, quote) = rest.split_once('|').unwrap_or((rest, ""));
        let file = file.trim().trim_matches(['`', '"']);
        let quote = quote.trim().strip_prefix("QUOTE:").unwrap_or("").trim().trim_matches(['`', '"']);
        let path = if Path::new(file).is_absolute() { PathBuf::from(file) } else { folder.join(file) };
        let real = fs::canonicalize(&path).map_err(|_| format!("there is no file {file}"))?;
        if !real.starts_with(&root) {
            return Err(format!("{file} is outside the folder"));
        }
        if is_plain(file) && !quote.is_empty() {
            let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
            if !squash(&fs::read_to_string(&real).unwrap_or_default()).contains(&squash(quote)) {
                return Err(format!("the quoted words are not in {file}"));
            }
        }
        count += 1;
    }
    if count == 0 { Err("no SOURCE line, so nothing can be checked".into()) } else { Ok(count) }
}

fn brief(spec: &Spec, subject: &str, last: &str) -> String {
    let again = if last.is_empty() { String::new() } else { format!("\nYour last answer was refused by Zwake: {last}. Fix exactly that.\n") };
    format!(
        "Eng.Awni's job: {}\nYour part is only the folder `{subject}`. Read it, change nothing.\n\
         Answer in under 250 words: what is asked, what is already there, what is missing, any deadline written.\n\
         If a file can't be read, say so, never guess.\n\
         End with one line per fact, exactly: SOURCE: {subject}/<file path> | QUOTE: <a few words copied from it>\n{again}",
        spec.goal
    )
}

struct Log {
    events: PathBuf,
    start: Instant,
}

impl Log {
    fn add(&self, who: &str, what: &str, try_n: u32) {
        let line = json!({"t_ms": self.start.elapsed().as_millis() as u64, "who": who, "what": what, "try": try_n}).to_string();
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&self.events) {
            // one write per line: agents log at the same time and pieces would interleave
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }
}

fn stop_asked(data: &Path, name: &str) -> bool {
    registry::read_control(data, name).is_some_and(|c| c == "stop")
}

fn work(spec: &Spec, subject: &str, run: &Runner, log: &Log, data: &Path, name: &str) -> Result1 {
    let mut out = Result1 { subject: subject.into(), passed: false, tries: 0, by_foreman: false, text: String::new(), problem: String::new() };
    // the cheap agent gets its tries, then the Foreman does it once itself
    for attempt in 1..=MAX_SUB_TRIES + 1 {
        if stop_asked(data, name) {
            out.problem = "stopped".into();
            break;
        }
        let by_foreman = attempt > MAX_SUB_TRIES;
        let model = if by_foreman { &spec.foreman } else { &spec.cheap };
        log.add(subject, if by_foreman { "foreman start" } else { "start" }, attempt);
        let answer = run(model, &brief(spec, subject, &out.problem), &spec.folder);
        (out.tries, out.by_foreman) = (attempt, by_foreman);
        let checked = answer.and_then(|text| {
            out.text = text;
            check_sources(&out.text, &spec.folder)
        });
        match checked {
            Ok(_) => {
                log.add(subject, "passed", attempt);
                (out.passed, out.problem) = (true, String::new());
                break;
            }
            Err(why) => {
                log.add(subject, &format!("refused: {why}"), attempt);
                out.problem = why;
            }
        }
    }
    out
}

/// Runs the whole job and returns where the report was written
pub fn run(spec: &Spec, data: &Path, id: &str, runner: Runner) -> io::Result<(PathBuf, Vec<Result1>)> {
    let dir = data.join("sessions").join(id);
    fs::create_dir_all(&dir)?;
    let log = Log { events: dir.join("events.jsonl"), start: Instant::now() };
    let mut foreman = Foreman::new(id, &spec.foreman, spec.folder.clone(), crate::doors::PING_MAX, Instant::now());
    let _ = fs::remove_file(registry::control_dir(data).join(id));
    let now = || SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let subjects: Vec<String> = spec.subjects.clone();
    foreman.task = spec.goal.clone();
    for s in &subjects {
        foreman.spawn_sub(s, &spec.goal);
    }
    foreman.write_status(data, now())?;
    let results = Mutex::new(Vec::new());
    for batch in subjects.chunks(MAX_AGENTS) {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = batch.iter().map(|s| { let (runner, log) = (&runner, &log); scope.spawn(move || work(spec, s, runner, log, data, id)) }).collect();
            // the card stays fresh while they work, or Zwake Main shows the session as dead
            while jobs.iter().any(|j| !j.is_finished()) {
                std::thread::sleep(Duration::from_millis(200));
                if foreman.last_ping + 5 <= now() {
                    let _ = foreman.write_status(data, now());
                }
            }
            for job in jobs {
                if let Ok(done) = job.join() {
                    foreman.finish_sub(&done.subject);
                    results.lock().unwrap().push(done);
                }
            }
        });
    }
    let results = results.into_inner().unwrap();
    let stopped = stop_asked(data, id);
    let failed: Vec<&str> = results.iter().filter(|r| !r.passed).map(|r| r.subject.as_str()).collect();
    // one last read by the Foreman, only over answers whose sources held up
    let good: String = results.iter().filter(|r| r.passed).map(|r| format!("## {}\n{}\n\n", r.subject, r.text)).collect();
    let summary = if good.is_empty() || stopped {
        String::new()
    } else {
        log.add("foreman", "summary", 1);
        runner(&spec.foreman, &format!("Put these checked reports in order of urgency, under 150 words, one line per subject, invent nothing. Job: {}\n\n{good}", spec.goal), &spec.folder).unwrap_or_default()
    };
    let mut report = format!("# {}\n\n{}\n\n", spec.goal, if summary.is_empty() { "No summary" } else { &summary });
    for r in &results {
        let by = if r.by_foreman { ", done by the Foreman" } else { "" };
        let unread = unread_quotes(&r.text);
        let note = if unread == 0 { String::new() } else { format!(", {unread} PDF or Word quotes NOT checked, only that the file exists") };
        let state = if r.passed { format!("checked, tries: {}{by}{note}", r.tries) } else { format!("NOT DONE: {}", r.problem) };
        report.push_str(&format!("## {} ({state})\n\n{}\n\n", r.subject, r.text));
    }
    let path = dir.join("report.md");
    fs::write(&path, report)?;
    foreman.state = if stopped { "stopped" } else if failed.is_empty() { "done" } else { "waiting" }.into();
    foreman.needs_you = if failed.is_empty() { String::new() } else { format!("could not do: {}", failed.join(", ")) };
    foreman.end_all_subs();
    foreman.write_status(data, now())?;
    log.add("foreman", &foreman.state, 1);
    Ok((path, results))
}

/// A real read only Claude turn: reads inside the folder, every ask is refused unless it only looks
pub fn claude_runner(system: String) -> Runner {
    use crate::link::{Event, Job, Link, Msg, Stopper};
    Arc::new(move |model, prompt, folder| {
        let (tx, rx) = std::sync::mpsc::channel();
        let link = Link { who: "sub".into(), tx };
        let stop = Stopper::default();
        let job = Job {
            prompt: prompt.into(),
            system: Some(system.clone()),
            model: Some(model.into()),
            session: None,
            effort: None,
            mcp: false,
            read_only: true,
            cwd: Some(folder.to_path_buf()),
            stop: stop.clone(),
        };
        let turn = std::thread::spawn(move || crate::claude::turn(job, &link));
        let deadline = Instant::now() + Duration::from_secs(600);
        let mut text = String::new();
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Msg::From(_, Event::Say(t) | Event::Chunk(t))) => text.push_str(&t),
                Ok(Msg::From(_, Event::Ask { looks, reply, .. })) => {
                    let _ = reply.send(looks);
                }
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    stop.stop();
                    return Err("no answer in 10 minutes".into());
                }
            }
        }
        match turn.join() {
            Ok(Ok(())) if !text.trim().is_empty() => Ok(text),
            Ok(Ok(())) => Err("it said nothing".into()),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("the agent crashed".into()),
        }
    })
}

/// `zwake foreman <folder> <goal> [--only a,b,c] [--extra file]`
pub fn command(args: &[String], data: &Path) -> Result<String, String> {
    let (Some(folder), Some(goal)) = (args.first(), args.get(1)) else { return Err("zwake foreman <folder> <goal> [--only a,b,c] [--extra file]".into()) };
    let folder = PathBuf::from(folder);
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let subjects: Vec<String> = flag("--only").map_or_else(|| parts_of(&folder), |s| s.split(',').map(|x| x.trim().to_string()).collect());
    if subjects.is_empty() {
        return Err(format!("no files to read in {}", folder.display()));
    }
    let mut system = format!("You read for Eng.Awni inside Azaro Zwake. You can't change anything. Plain English.\n{}", fs::read_to_string(data.join("shared").join("ZWAKE.md")).unwrap_or_default());
    if let Some(file) = flag("--extra") {
        system.push_str(&format!("\n{}", fs::read_to_string(file).map_err(|e| format!("can't read {file}: {e}"))?));
    }
    // his rule: uni work is always judged by the BTEC command verbs
    let btec = std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".claude/skills/btec-command-verbs/SKILL.md"));
    if flag("--extra").is_none() && folder.components().any(|c| c.as_os_str().eq_ignore_ascii_case("Uni")) {
        system.push_str(&format!("\n{}", btec.and_then(|p| fs::read_to_string(p).ok()).unwrap_or_default()));
    }
    let spec = Spec { folder, goal: goal.clone(), subjects, cheap: "haiku".into(), foreman: "sonnet".into() };
    // the card shows this name, so it starts with the folder's
    let place: String = spec.folder.file_name().and_then(|n| n.to_str()).unwrap_or("job").chars().filter(char::is_ascii_alphanumeric).take(20).collect();
    let id = format!("{place}-{}", SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs()) % 100_000);
    let (report, results) = run(&spec, data, &id, claude_runner(system)).map_err(|e| e.to_string())?;
    let done = results.iter().filter(|r| r.passed).count();
    Ok(format!("{done} of {} checked\n\n{}\n\nFull report: {}", results.len(), summary_of(&fs::read_to_string(&report).unwrap_or_default()), report.display()))
}

/// What stands between the report's title and its first section: the part to read in the chat
fn summary_of(report: &str) -> &str {
    report.split("\n## ").next().unwrap_or("").split_once('\n').map_or("", |(_, rest)| rest.trim())
}

/// The events of one job, oldest first
pub fn events(data: &Path, id: &str) -> Vec<Value> {
    fs::read_to_string(data.join("sessions").join(id).join("events.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> (PathBuf, Spec) {
        let root = std::env::temp_dir().join(format!("zwake-job-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for s in ["a", "b", "c"] {
            fs::create_dir_all(root.join("uni").join(s)).unwrap();
            fs::write(root.join("uni").join(s).join("brief.md"), format!("Evaluate topic {s} by Friday")).unwrap();
        }
        fs::create_dir_all(root.join("uni").join("empty")).unwrap();
        let folder = root.join("uni");
        let spec = Spec { subjects: subjects_of(&folder), folder, goal: "what is missing".into(), cheap: "cheap".into(), foreman: "boss".into() };
        (root, spec)
    }

    fn honest(subject: &str) -> String {
        format!("missing the essay\nSOURCE: {subject}/brief.md | QUOTE: Evaluate topic {subject}")
    }

    fn part(prompt: &str) -> String {
        prompt.split("folder `").nth(1).and_then(|r| r.split('`').next()).unwrap_or("").to_string()
    }

    #[test]
    fn a_folder_of_only_files_gets_one_agent() {
        let (root, spec) = folder("flat");
        assert_eq!(parts_of(&spec.folder), spec.subjects);
        assert_eq!(parts_of(&spec.folder.join("a")), ["."]);
        assert!(parts_of(&spec.folder.join("empty")).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn three_agents_really_work_at_the_same_time() {
        let (root, spec) = folder("parallel");
        assert_eq!(spec.subjects, ["a", "b", "c"], "the empty folder gets no agent");
        let run_one: Runner = Arc::new(|_, prompt, _| {
            std::thread::sleep(Duration::from_millis(600));
            Ok(honest(&part(prompt)))
        });
        let began = Instant::now();
        let (report, results) = run(&spec, &root.join("data"), "j", run_one).unwrap();
        // 3 agents and the summary at 0.6 s each: one after another would be 2.4 s
        assert!(began.elapsed() < Duration::from_millis(2000), "{:?}", began.elapsed());
        assert!(results.iter().all(|r| r.passed && r.tries == 1));
        let text = fs::read_to_string(report).unwrap();
        assert!(text.contains("missing the essay"));
        assert!(summary_of(&text).starts_with("missing") && !summary_of(&text).contains("## "), "{}", summary_of(&text));
        assert_eq!(registry::read(&root.join("data"), "j").unwrap().state, "done");
        let starts = events(&root.join("data"), "j").iter().filter(|e| e["what"] == "start").count();
        assert_eq!(starts, 3);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn three_bad_tries_then_the_foreman_once_then_it_tells_him_and_keeps_the_rest() {
        let (root, spec) = folder("tries");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let run_one: Runner = Arc::new(move |model, prompt, _| {
            let who = part(prompt);
            seen.lock().unwrap().push((model.to_string(), who.clone()));
            Ok(if who == "b" { "SOURCE: b/brief.md | QUOTE: words that are not there".into() } else { honest(&who) })
        });
        let (report, results) = run(&spec, &root.join("data"), "j", run_one).unwrap();
        let b: Vec<String> = calls.lock().unwrap().iter().filter(|c| c.1 == "b").map(|c| c.0.clone()).collect();
        assert_eq!(b, ["cheap", "cheap", "cheap", "boss"]);
        assert_eq!(results.iter().filter(|r| r.passed).count(), 2);
        assert!(fs::read_to_string(report).unwrap().contains("NOT DONE"));
        let card = registry::read(&root.join("data"), "j").unwrap();
        assert_eq!(card.state, "waiting");
        assert!(card.needs_you.contains('b'), "{}", card.needs_you);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invented_sources_and_quotes_are_caught() {
        let (root, spec) = folder("sources");
        assert_eq!(check_sources(&honest("a"), &spec.folder), Ok(1));
        assert_eq!(unread_quotes("SOURCE: a/brief.pdf | QUOTE: x\nSOURCE: a/brief.md | QUOTE: y"), 1);
        assert!(check_sources("no sources at all", &spec.folder).is_err());
        assert!(check_sources("SOURCE: a/ghost.md | QUOTE: x", &spec.folder).is_err());
        assert!(check_sources("SOURCE: a/brief.md | QUOTE: invented words", &spec.folder).is_err());
        fs::write(root.join("outside.md"), "secret").unwrap();
        assert!(check_sources("SOURCE: ../outside.md | QUOTE: secret", &spec.folder).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
