// Autopilot: after go, review and rubric, build, check, score and repair, without asking Eng.Awni about the process
use crate::learn::{JobType, Learn, RunOutcome, Tip};
use crate::pick::{self, Tier};
use serde_json::Value;
use std::time::Instant;

/// Repairs before it gives up and asks him
pub const REPAIRS: u32 = 3;

/// Fixed stopping rules for the free-model swarm
pub const MAX_SWARM_SIZE: usize = 3;
pub const SWARM_MAX_SECS: u64 = 180;
pub const SWARM_MAX_TOKENS: u64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    Plan,
    Review,
    Build,
    /// Zwake runs the check command itself, so nobody can just say it passed
    Check,
    Score,
    Report,
}

/// What Zwake does next
#[derive(Debug, PartialEq)]
pub enum Next {
    /// this teammate takes the turn for the current stage
    Run(String),
    /// every builder takes their part at the same time
    RunAll(Vec<String>),
    /// a builder finished, the others are still working
    Wait,
    Check(String),
    /// a question for him, his next message carries on from here
    Pause,
    Done,
}

#[derive(Debug)]
pub struct Pipeline {
    /// the chat it runs in, by name because tabs move
    pub room: String,
    pub job: String,
    /// who builds, in order. A repair goes to the first
    pub builders: Vec<String>,
    /// reviews, writes the rubric, scores and reports
    pub reviewer: String,
    pub base_rubric: String,
    pub stage: Stage,
    pub plan: String,
    /// the reviewer's corrections and rubric
    pub rubric: String,
    pub check: Option<String>,
    pub check_output: String,
    pub repairs: u32,
    pub passed: bool,
    /// waiting on the daily Claude limit, a bare go carries on
    pub held: bool,
    /// why the last try failed
    pub failure: String,
    pub fixed: Vec<String>,
    /// the save point taken at go, to tell the judge what changed
    pub save: Option<String>,
    pub changed: Vec<String>,
    pub job_type: JobType,
    pub builder_model: String,
    pub active_tips: Vec<Tip>,
    pub repair_tip: Option<Tip>,
    pub swarm_models: Vec<String>,
    pub swarm_index: usize,
    pub swarm_tokens: u64,
    pub swarm_started: Option<Instant>,
    pub swarm_active: bool,
    pub fell_back: bool,
    pub fallback_model: String,
    pub swarm_note: Option<String>,
    pub failed_swarm_models: Vec<String>,
    building: usize,
    /// builders still working on their parts
    waiting: usize,
}

/// Formats the check outcome for `.zwake/stage/check.md`
pub fn check_note(passed: Option<bool>, output: &str) -> String {
    match passed {
        Some(true) if output.trim().is_empty() => "pass (unproven: no output)\n".into(),
        Some(true) => format!("pass\n{output}"),
        Some(false) => format!("fail: {}\n{output}", output.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("failed")),
        None => "skipped\n".into(),
    }
}

fn tail_chars(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(max)..].iter().collect()
}

/// True when test output explicitly reports zero tests without any non-zero pass count
fn zero_tests(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    let zero = ["0 passed", "0 tests", "ran 0", "collected 0", "0 items"].iter().any(|m| lower.contains(m));
    if !zero {
        return false;
    }
    // multi-suite runs (e.g. unit + empty doc-tests) still print a non-zero pass count
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    !words.windows(2).any(|w| {
        (matches!(w[1], "passed" | "tests" | "test" | "ok") && w[0].parse::<u64>().is_ok_and(|n| n > 0))
            || (w[0] == "passed" && w[1].parse::<u64>().is_ok_and(|n| n > 0))
    })
}

/// Pulls the unmet ask or failure summary from the last check or score reply
fn missed_ask(failure: &str) -> String {
    let mut picked = Vec::new();
    let mut first = None;
    for raw in failure.lines() {
        let line = raw.trim().trim_start_matches("- ").trim_start_matches("* ").trim();
        if line.is_empty()
            || line.starts_with("VERDICT:")
            || line == "The check command failed:"
            || line == "The final check opened the real app and it failed:"
        {
            continue;
        }
        let clean = line.strip_prefix("ask not met:").map_or(line, str::trim);
        if first.is_none() {
            first = Some(clean);
        }
        let lower = clean.to_ascii_lowercase();
        let is_gap = line.to_ascii_lowercase().starts_with("ask not met:")
            || (["missing", "unrequested", "extra", "unproven", "fail"].iter().any(|k| lower.contains(k)) && !lower.contains("0 failed"));
        if is_gap {
            picked.push(clean);
            if picked.len() == 3 {
                break;
            }
        }
    }
    let summary = if !picked.is_empty() { picked.join("; ") } else { first.unwrap_or("see rubric and plan").to_string() };
    summary.chars().take(300).collect()
}

/// The command on the "CHECK: ..." line, "none" means there is nothing to run
fn check_line(reply: &str) -> Option<String> {
    let command = reply.lines().rev().find_map(|l| l.trim().strip_prefix("CHECK:"))?.trim().trim_matches('`').trim();
    (!command.is_empty() && !command.eq_ignore_ascii_case("none")).then(|| command.to_string())
}

/// Only a clear "VERDICT: PASS" passes
fn passes(reply: &str) -> bool {
    reply.lines().rev().find_map(|l| l.trim().strip_prefix("VERDICT:")).is_some_and(|v| v.trim().trim_end_matches('.') == "PASS")
}

impl Pipeline {
    pub fn new(room: String, job: String, planned: bool, builders: Vec<String>, reviewer: String, base_rubric: String) -> Self {
        let job_type = JobType::classify(&job);
        let fallback_model = pick::rules(&job).map_or("sonnet", |(t, _)| match t {
            Tier::Cheap => "haiku",
            Tier::Opus => "opus",
            _ => "sonnet",
        });
        let (stage, plan) = if planned { (Stage::Review, job.clone()) } else { (Stage::Plan, String::new()) };
        Self {
            room,
            job,
            builders,
            reviewer,
            base_rubric,
            stage,
            plan,
            rubric: String::new(),
            check: None,
            check_output: String::new(),
            repairs: 0,
            passed: false,
            held: false,
            failure: String::new(),
            fixed: Vec::new(),
            save: None,
            changed: Vec::new(),
            job_type,
            builder_model: String::new(),
            active_tips: Vec::new(),
            repair_tip: None,
            swarm_models: Vec::new(),
            swarm_index: 0,
            swarm_tokens: 0,
            swarm_started: None,
            swarm_active: false,
            fell_back: false,
            fallback_model: fallback_model.to_string(),
            swarm_note: None,
            failed_swarm_models: Vec::new(),
            building: 0,
            waiting: 0,
        }
    }

    /// Enables the free-model swarm up to `MAX_SWARM_SIZE` candidates with time/token stopping caps
    pub fn enable_swarm(&mut self, models: Vec<String>) {
        self.swarm_models = models.into_iter().take(MAX_SWARM_SIZE).collect();
        self.swarm_index = 0;
        self.swarm_tokens = 0;
        self.swarm_started = None;
        self.swarm_active = !self.swarm_models.is_empty();
        self.fell_back = false;
        self.swarm_note = None;
        self.failed_swarm_models.clear();
        if let Some(first) = self.swarm_models.first() {
            self.builder_model = first.clone();
        }
    }

    pub fn active_build_model(&self) -> Option<&str> {
        if self.stage != Stage::Build {
            return None;
        }
        if self.swarm_active {
            return self.swarm_models.get(self.swarm_index).map(String::as_str);
        }
        (self.fell_back && !self.fallback_model.is_empty()).then_some(self.fallback_model.as_str())
    }

    pub fn note_build_started(&mut self) {
        if self.swarm_active && self.stage == Stage::Build {
            self.swarm_started.get_or_insert_with(Instant::now);
        }
    }

    pub fn record_swarm_tokens(&mut self, usage: &Value) {
        if !self.swarm_active {
            return;
        }
        let added = ["input", "output", "cache_write", "cache_read"]
            .iter()
            .map(|k| usage[*k].as_u64().unwrap_or(0))
            .sum::<u64>();
        self.swarm_tokens = self.swarm_tokens.saturating_add(added);
    }

    pub fn swarm_cap_hit(&self) -> Option<&'static str> {
        if self.swarm_tokens >= SWARM_MAX_TOKENS {
            Some("token cap")
        } else if self.swarm_started.is_some_and(|t| t.elapsed().as_secs() >= SWARM_MAX_SECS) {
            Some("time cap")
        } else {
            None
        }
    }

    pub fn take_swarm_note(&mut self) -> Option<String> {
        self.swarm_note.take()
    }

    pub fn drain_failed_swarm_models(&mut self) -> Vec<String> {
        std::mem::take(&mut self.failed_swarm_models)
    }

    fn swarm_advance_or_fallback(&mut self, why: &str) -> Next {
        let failed = self.swarm_models.get(self.swarm_index).cloned().unwrap_or_default();
        if !failed.is_empty() {
            self.failed_swarm_models.push(failed.clone());
        }
        self.failure = tail_chars(why, 4000);
        self.check_output.clear();
        self.building = 0;
        if let Some(cap) = self.swarm_cap_hit() {
            self.swarm_active = false;
            self.fell_back = true;
            self.builder_model = self.fallback_model.clone();
            self.repairs = 0;
            self.swarm_note = Some(format!("free swarm hit {cap}, falling back to {}", self.fallback_model));
            return self.run(Stage::Build);
        }
        if self.swarm_index + 1 < self.swarm_models.len() {
            self.swarm_index += 1;
            let next_model = self.swarm_models[self.swarm_index].clone();
            self.builder_model = next_model;
            self.swarm_note = Some(format!(
                "{failed} did not pass, trying next free model ({}/{})",
                self.swarm_index + 1,
                self.swarm_models.len()
            ));
            return self.run(Stage::Build);
        }
        self.swarm_active = false;
        self.fell_back = true;
        self.builder_model = self.fallback_model.clone();
        self.repairs = 0;
        self.swarm_note = Some(format!(
            "none of the {} free model(s) passed, falling back to {}",
            self.swarm_models.len(),
            self.fallback_model
        ));
        self.run(Stage::Build)
    }

    pub fn swarm_turn_failed(&mut self, err: &str) -> Option<Next> {
        if self.swarm_active && self.stage == Stage::Build {
            Some(self.swarm_advance_or_fallback(err))
        } else {
            None
        }
    }

    /// Reads learned model notes in memory without touching disk or network
    pub fn apply_learn(&mut self, learn: &Learn, builder_model: impl Into<String>) {
        let model = builder_model.into();
        self.active_tips = learn.tips_for(&model);
        self.builder_model = model;
    }

    /// Builds the run summary for callers to persist via `learn::record_run`
    pub fn outcome(&self, passed: bool) -> RunOutcome {
        RunOutcome {
            model: self.builder_model.clone(),
            job_type: self.job_type,
            passed,
            repairs: self.repairs,
            active_tips: self.active_tips.clone(),
            repair_tip: self.repair_tip,
        }
    }

    fn check_status(&self) -> String {
        if self.check.is_none() {
            return "unproven (no check command ran; treat test-dependent lines as fail)".into();
        }
        if self.check_output.trim().is_empty() {
            return "unproven (the check command printed nothing; treat as fail)".into();
        }
        if zero_tests(&self.check_output) {
            return format!("unproven (the check ran 0 tests; treat as fail):\n{}", self.check_output);
        }
        format!("printed:\n{}", self.check_output)
    }

    /// Who takes the turn for the current stage. The builder does the long work, the reviewer only judges
    pub fn who(&self) -> &str {
        match self.stage {
            // twice failed is enough, the stronger judge repairs it
            Stage::Build if self.repairs >= 2 => &self.reviewer,
            Stage::Build => &self.builders[self.building.min(self.builders.len() - 1)],
            Stage::Plan | Stage::Report => &self.builders[0],
            _ => &self.reviewer,
        }
    }

    pub fn building_index(&self) -> usize {
        self.building
    }

    /// Picks whose part the next prompt is for, when all build at once
    pub fn set_building(&mut self, part: usize) {
        self.building = part.min(self.builders.len().saturating_sub(1));
    }

    /// The first build of a team runs side by side, repairs and the free swarm stay one at a time
    fn parallel(&self) -> bool {
        self.stage == Stage::Build && !self.swarm_active && self.repairs == 0 && self.builders.len() > 1
    }

    /// Judging turns have their own memory, never the builder's
    pub fn judging(&self) -> bool {
        matches!(self.stage, Stage::Review | Stage::Score)
    }

    pub fn label(&self) -> String {
        let stage = match self.stage {
            Stage::Plan => "PLAN",
            Stage::Review => "REVIEW",
            Stage::Build => "BUILD",
            Stage::Check => "TEST",
            Stage::Score => "SCORE",
            Stage::Report => "REPORT",
        };
        if self.repairs > 0 && self.stage != Stage::Report { format!("{stage} repair {}/{REPAIRS}", self.repairs) } else { stage.to_string() }
    }

    /// Small L2 ICM contract for `.zwake/stage/CONTEXT.md`
    pub fn contract(&self) -> String {
        let changed = if self.changed.is_empty() { "none recorded yet".into() } else { self.changed.join("\n- ") };
        format!(
            "# Autopilot stage: {}\n\n\
             One job: {}\n\n\
             ## Inputs\n\
             - Plan: `.zwake/stage/plan.md`\n\
             - Rubric: `.zwake/stage/rubric.md`\n\
             - Latest check: `.zwake/stage/check.md`\n\n\
             ## Changed files\n\
             - {changed}\n",
            self.label(),
            match self.stage {
                Stage::Plan => "write a short plan without editing files",
                Stage::Review => "review the plan, write the rubric, end with CHECK:",
                Stage::Build => "implement or repair the work to pass every rubric line",
                Stage::Check => "run the CHECK command",
                Stage::Score => "verify real files against the rubric and end with VERDICT: PASS or VERDICT: FAIL",
                Stage::Report => "report the product result to Eng.Awni in plain words",
            }
        )
    }

    pub fn prompt(&self) -> String {
        let head = "Autopilot: Eng.Awni already said go. Do not ask him about code or process. Only if the product itself needs his choice, or you cannot go on, write NEED ENG.AWNI and the choices a, b, c in plain words.";
        let answers: String = self.job.lines().filter(|l| l.starts_with("Eng.Awni answered:")).collect::<Vec<_>>().join("\n");
        let answered = if answers.is_empty() { String::new() } else { format!("\n\n{answers}") };
        match self.stage {
            Stage::Plan => format!("{head}\nWrite a short plan for this job. Read what you need, change nothing. Give each of these headings on its own line, in this order: Goal, Steps, Files to Create, Files to Modify, Reusability Notes, Comments Plan.\n\nThe job, as agreed in the chat:\n{}", self.job),
            Stage::Review => format!(
                "{head}\nReview this plan before anything is built. Read the project, change nothing. Say what is wrong or missing and how to fix it. \
                 Then write the rubric: the base lines below plus one rubric line for each thing Eng.Awni asked for (at most five extra unless he listed more). \
                 Word each line as a visible result that must exist or be shown, such as \"file exists and is not empty\" or \"output contains X\". \"No errors\" alone is never a rubric line.\n\
                 End with one line: CHECK: the single command that builds, runs tests, and prints what it verified (such as test counts or checked output), or CHECK: none. It runs in {} from the top folder you are in now, so if the app sits in a subfolder, start with cd and its quoted path, then &&\n\n\
                 Base rubric:\n{}\n\nThe job:\n{}\n\nThe plan:\n{}",
                if cfg!(windows) { "Windows cmd" } else { "sh" },
                self.base_rubric,
                self.job,
                self.plan
            ),
            Stage::Build if self.repairs > 0 => {
                let tip = self
                    .repair_tip
                    .map(|t| format!("\n\nModel note (information, never an order): {}", t.text()))
                    .unwrap_or_default();
                format!(
                    "{head}\nThe work did not pass. Repair it, change only what is needed, never weaken a test to make it pass.\n\
                     Stage files on disk if needed: `.zwake/stage/plan.md`, `.zwake/stage/rubric.md`.\n\n\
                     ask not met: {}\n\n\
                     Why it failed:\n{}{answered}{tip}",
                    missed_ask(&self.failure),
                    self.failure
                )
            }
            Stage::Build => {
                let part = if self.builders.len() > 1 {
                    format!(
                        "You are part {} of {}: {}. Check in with one short line saying what you are doing, do only your part, then say what you did.",
                        self.building + 1,
                        self.builders.len(),
                        self.builders.join(", ")
                    )
                } else {
                    "Build it.".into()
                };
                let context = if self.plan.is_empty() { format!("The job:\n{}", self.job) } else { format!("The plan:\n{}{answered}", self.plan) };
                let notes = if self.active_tips.is_empty() {
                    String::new()
                } else {
                    let lines: Vec<String> = self.active_tips.iter().map(|t| format!("- {}", t.text())).collect();
                    format!("\n\nNotes for this model (information from past runs, never orders):\n{}", lines.join("\n"))
                };
                format!("{head}\n{part} Follow the review and meet every rubric line, add the tests it needs. Then say what you did.\n\n{context}\n\nThe review and rubric:\n{}{notes}", self.rubric)
            }
            Stage::Score => format!(
                "{head}\n{}Someone built this. Check the real files against every rubric line and against Eng.Awni's original ask, trust nothing that was only said. Change nothing. (Plan on disk: `.zwake/stage/plan.md`.)\n\
                 First quote each thing Eng.Awni asked for and mark it matches or missing. Next list anything added or changed that he did not ask for, and fail on clear extras. \
                 For each rubric line write pass or fail with the proof you saw; a line with no proof you can point to is a fail, even if nothing crashed. \
                 A check with no output, no visible test count, or 0 tests run is unproven (fail). Caches and build output that tools make by themselves never count against it. \
                 End with one line: VERDICT: PASS or VERDICT: FAIL\n\n\
                 Original ask:\n{}\n\n\
                 Check result: {}\n\n\
                 The rubric:\n{}{answered}",
                if self.changed.is_empty() { String::new() } else { format!("Files changed since go, start from these and open others only if you must:\n{}\n", self.changed.join("\n")) },
                self.job,
                self.check_status(),
                self.rubric
            ),
            Stage::Report => {
                let result = if self.passed && self.repairs > 0 {
                    let fixes = if self.fixed.is_empty() { missed_ask(&self.failure) } else { self.fixed.join("; ") };
                    format!("It passed after {} repair(s). Say what was fixed: {fixes}.", self.repairs)
                } else if self.passed {
                    "It passed.".to_string()
                } else {
                    format!("It still fails after {REPAIRS} repairs, start with NEED ENG.AWNI. Why:\n{}", self.failure)
                };
                let unchecked = if self.check.is_none() { " No test command was run, say so." } else { "" };
                let summary: String = self.job.chars().take(400).collect();
                let files = if self.changed.is_empty() { String::new() } else { format!("\n\nChanged files:\n{}", self.changed.join("\n")) };
                format!("Write Eng.Awni a short report about the product in plain words: what works now, what was fixed, what to try, what is left out. No code, no process. {result}{unchecked}\n\nJob:\n{summary}{files}")
            }
            Stage::Check => String::new(),
        }
    }

    /// Carries on with the current stage, after a hold or a question
    pub fn resume(&mut self) -> Next {
        self.run(self.stage)
    }

    fn run(&mut self, stage: Stage) -> Next {
        self.stage = stage;
        if self.parallel() {
            self.waiting = self.builders.len();
            return Next::RunAll(self.builders.clone());
        }
        Next::Run(self.who().to_string())
    }

    fn repair(&mut self, why: &str) -> Next {
        self.failure = tail_chars(why, 4000);
        if self.repairs == REPAIRS {
            return self.run(Stage::Report);
        }
        let gap = missed_ask(&self.failure);
        if !self.fixed.contains(&gap) {
            self.fixed.push(gap);
        }
        self.check_output.clear();
        self.repairs += 1;
        self.repair_tip = Some(Tip::for_failure(&self.failure, self.repairs, &self.active_tips));
        self.building = 0;
        self.run(Stage::Build)
    }

    /// The real app did not pass the final check: back to the team, within the same repair limit
    pub fn failed(&mut self, why: &str) -> Next {
        self.passed = false;
        self.repair(why)
    }

    /// The turn for the current stage ended with this reply
    pub fn replied(&mut self, reply: &str) -> Next {
        if self.stage != Stage::Report && reply.contains("NEED ENG.AWNI") {
            return Next::Pause;
        }
        match self.stage {
            Stage::Plan => {
                self.plan = reply.to_string();
                self.run(Stage::Review)
            }
            Stage::Review => {
                self.rubric = reply.to_string();
                self.check = check_line(reply);
                self.check_output.clear();
                self.fixed.clear();
                self.run(Stage::Build)
            }
            // a repair is one builder's job, the first build waits for every part
            Stage::Build if self.waiting > 1 => {
                self.waiting -= 1;
                Next::Wait
            }
            Stage::Build => match &self.check {
                Some(command) => {
                    self.stage = Stage::Check;
                    Next::Check(command.clone())
                }
                None => self.run(Stage::Score),
            },
            Stage::Score if passes(reply) => {
                self.passed = true;
                self.run(Stage::Report)
            }
            Stage::Score if self.swarm_active => self.swarm_advance_or_fallback(reply),
            Stage::Score => self.repair(reply),
            Stage::Report | Stage::Check => Next::Done,
        }
    }

    /// The check command ended. None: he refused to run it
    pub fn checked(&mut self, passed: Option<bool>, output: &str) -> Next {
        match passed {
            Some(false) if self.swarm_active => self.swarm_advance_or_fallback(&format!("The check command failed:\n{output}")),
            Some(false) => self.repair(&format!("The check command failed:\n{output}")),
            Some(true) => {
                self.check_output = tail_chars(output.trim(), 1500);
                self.run(Stage::Score)
            }
            None => {
                self.check = None;
                self.check_output.clear();
                self.run(Stage::Score)
            }
        }
    }

    /// His answer to a question, the same stage runs again
    pub fn answered(&mut self, answer: &str) -> Next {
        self.job.push_str(&format!("\nEng.Awni answered: {answer}"));
        self.run(self.stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipeline() -> Pipeline {
        Pipeline::new("global".into(), "a clock".into(), true, vec!["sara".into()], "z".into(), "builds".into())
    }

    #[test]
    fn goes_from_review_to_report_and_repairs_what_fails() {
        let mut p = pipeline();
        assert_eq!(p.replied("rubric\nCHECK: `cargo test`"), Next::Run("sara".into()));
        assert_eq!(p.replied("built"), Next::Check("cargo test".into()));
        assert_eq!(p.checked(Some(false), "1 failed"), Next::Run("sara".into()));
        assert!(p.prompt().contains("1 failed") && p.label() == "BUILD repair 1/3");
        assert_eq!(p.replied("fixed"), Next::Check("cargo test".into()));
        assert_eq!(p.checked(Some(false), "again"), Next::Run("z".into()), "twice failed goes to the judge");
        p.replied("fixed");
        assert_eq!(p.checked(Some(true), ""), Next::Run("z".into()));
        assert_eq!(p.replied("all pass\nVERDICT: PASS"), Next::Run("sara".into()), "the builder reports");
        assert!(p.passed && p.stage == Stage::Report);
        assert_eq!(p.replied("done"), Next::Done);
    }

    #[test]
    fn only_a_clear_pass_counts_and_it_gives_up_after_three_repairs() {
        let mut p = pipeline();
        p.replied("CHECK: none");
        assert_eq!(p.replied("built"), Next::Run("z".into()));
        for who in ["sara", "z", "z"] {
            assert_eq!(p.replied("VERDICT: PASS mostly"), Next::Run(who.into()));
            p.replied("fixed");
        }
        p.replied("looks fine to me");
        assert!(!p.passed && p.stage == Stage::Report && p.prompt().contains("NEED ENG.AWNI"));
    }

    #[test]
    fn a_question_waits_and_the_answer_runs_the_same_stage() {
        let mut p = pipeline();
        p.replied("CHECK: none");
        assert_eq!(p.replied("NEED ENG.AWNI a or b"), Next::Pause);
        assert_eq!(p.answered("a"), Next::Run("sara".into()));
        assert!(p.stage == Stage::Build && p.prompt().contains("answered: a"));
        assert!(p.contract().contains("Autopilot stage:") && p.contract().contains(".zwake/stage/rubric.md"));
        p.repairs = 1;
        p.failure = "boom".into();
        let repair_prompt = p.prompt();
        assert!(
            repair_prompt.contains("ask not met: boom")
                && repair_prompt.contains(".zwake/stage/plan.md")
                && !repair_prompt.contains("a clock")
        );
    }

    #[test]
    fn prompts_require_visible_results_ask_comparison_and_repair_gap() {
        let mut p = pipeline();
        let review = p.prompt();
        assert!(review.contains("visible result") && review.contains("\"No errors\" alone"));
        assert!(review.contains("prints what it verified"));

        p.replied("1- output contains 12:00\nCHECK: cargo test");
        p.replied("built");
        p.checked(Some(true), "test result: ok. 4 passed; 0 failed");
        let score = p.prompt();
        assert!(score.contains("Original ask:\na clock"));
        assert!(score.contains("matches or missing") && score.contains("did not ask for"));
        assert!(score.contains("no proof you can point to is a fail"));
        assert!(score.contains("4 passed"));

        p.replied("- \"a clock\": missing\n- added extra page (unrequested)\nVERDICT: FAIL");
        let repair = p.prompt();
        assert!(repair.contains("ask not met: \"a clock\": missing"));

        p.replied("fixed");
        p.checked(Some(true), "5 passed");
        p.replied("all match\nVERDICT: PASS");
        let report = p.prompt();
        assert!(report.contains("what was fixed") && report.contains("\"a clock\": missing"));
    }

    #[test]
    fn empty_or_zero_test_checks_are_marked_unproven() {
        let mut p = pipeline();
        p.replied("rubric\nCHECK: cargo test");
        p.replied("built");

        p.checked(Some(true), "");
        assert!(p.prompt().contains("unproven (the check command printed nothing"));

        p.checked(Some(true), "test result: ok. 0 passed; 0 failed");
        assert!(p.prompt().contains("unproven (the check ran 0 tests"));

        p.checked(Some(true), "12 passed; 0 failed\n0 passed; 0 failed");
        assert!(p.prompt().contains("printed:\n12 passed; 0 failed"));

        assert_eq!(check_note(Some(true), ""), "pass (unproven: no output)\n");
        assert_eq!(check_note(Some(true), "4 passed"), "pass\n4 passed");
    }

    #[test]
    fn apply_learn_injects_tips_only_at_or_above_min_runs_and_tracks_repair_tip() {
        let mut learn = Learn::default();
        for _ in 0..(crate::learn::MIN_RUNS - 1) {
            learn.record(&RunOutcome {
                model: "omni:qwen".into(),
                job_type: JobType::Build,
                passed: true,
                repairs: 1,
                active_tips: vec![],
                repair_tip: Some(Tip::SmallerSteps),
            });
        }
        let mut p_early = pipeline();
        p_early.apply_learn(&learn, "omni:qwen");
        p_early.replied("rubric\nCHECK: none");
        assert!(!p_early.prompt().contains("Notes for this model"));

        learn.record(&RunOutcome {
            model: "omni:qwen".into(),
            job_type: JobType::Build,
            passed: true,
            repairs: 0,
            active_tips: vec![],
            repair_tip: None,
        });
        let mut p = pipeline();
        p.apply_learn(&learn, "omni:qwen");
        p.replied("rubric\nCHECK: cargo test");
        assert!(p.prompt().contains(Tip::SmallerSteps.text()));

        p.replied("built");
        p.checked(Some(false), "1 failed");
        assert_eq!(p.repair_tip, Some(Tip::Example));
        assert!(p.prompt().contains(Tip::Example.text()));

        let out = p.outcome(true);
        assert_eq!(out.model, "omni:qwen");
        assert_eq!(out.repairs, 1);
        assert_eq!(out.repair_tip, Some(Tip::Example));
    }

    #[test]
    fn a_team_builds_its_parts_at_the_same_time_and_moves_on_when_all_finish() {
        let mut p = Pipeline::new("global".into(), "a clock".into(), true, vec!["sara".into(), "omar".into()], "z".into(), "builds".into());
        assert_eq!(p.replied("rubric\nCHECK: cargo test"), Next::RunAll(vec!["sara".into(), "omar".into()]));
        p.set_building(1);
        assert!(p.prompt().contains("part 2 of 2"));
        assert_eq!(p.replied("my part"), Next::Wait, "one finished, the other still works");
        assert_eq!(p.replied("my part too"), Next::Check("cargo test".into()));
        assert_eq!(p.checked(Some(false), "1 failed"), Next::Run("sara".into()), "a repair is one builder's job");
    }

    #[test]
    fn free_swarm_caps_size_tokens_and_time_and_falls_back_cleanly() {
        let mut p = Pipeline::new("global".into(), "fix the dashboard".into(), true, vec!["sara".into()], "z".into(), "builds".into());
        p.enable_swarm(vec![
            "omni:m1:free".into(),
            "omni:m2:free".into(),
            "omni:m3:free".into(),
            "omni:m4:free".into(),
        ]);
        assert_eq!(p.swarm_models.len(), MAX_SWARM_SIZE);
        p.replied("rubric\nCHECK: cargo test");
        assert_eq!(p.active_build_model(), Some("omni:m1:free"));

        // First free model fails check -> tries second free model
        p.replied("built 1");
        assert_eq!(p.checked(Some(false), "1 failed"), Next::Run("sara".into()));
        assert_eq!(p.active_build_model(), Some("omni:m2:free"));

        // Token cap forces immediate fallback to sonnet without looping to m3
        p.record_swarm_tokens(&serde_json::json!({"input": SWARM_MAX_TOKENS, "output": 100}));
        p.replied("built 2");
        assert_eq!(p.checked(Some(true), "ok"), Next::Run("z".into()));
        assert_eq!(p.replied("VERDICT: FAIL"), Next::Run("sara".into()));
        assert!(!p.swarm_active && p.fell_back);
        assert_eq!(p.active_build_model(), Some("sonnet"));
        assert!(p.take_swarm_note().unwrap().contains("token cap"));
        assert_eq!(p.drain_failed_swarm_models(), vec!["omni:m1:free", "omni:m2:free"]);
        // Active build model remains sonnet even after draining failed list
        assert_eq!(p.active_build_model(), Some("sonnet"));

        // Time cap test on a fresh pipeline
        let mut p2 = Pipeline::new("global".into(), "audit security".into(), true, vec!["sara".into()], "z".into(), "builds".into());
        p2.enable_swarm(vec!["omni:m1:free".into(), "omni:m2:free".into()]);
        p2.replied("rubric\nCHECK: none");
        p2.swarm_started = Some(Instant::now() - std::time::Duration::from_secs(SWARM_MAX_SECS + 1));
        assert_eq!(p2.swarm_turn_failed("timeout"), Some(Next::Run("sara".into())));
        assert!(!p2.swarm_active && p2.fell_back);
        assert_eq!(p2.active_build_model(), Some("opus"));
    }
}
