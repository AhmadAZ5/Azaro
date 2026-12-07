// Autopilot: after go, review and rubric, build, check, score and repair, without asking Eng.Awni about the process

/// Repairs before it gives up and asks him
pub const REPAIRS: u32 = 3;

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
    /// who builds, in order. A repair climbs the cost ladder rather than handing over to the reviewer
    pub builders: Vec<String>,
    /// reviews, writes the rubric, scores and reports
    pub reviewer: String,
    pub base_rubric: String,
    pub stage: Stage,
    pub plan: String,
    /// the reviewer's corrections and rubric
    pub rubric: String,
    pub check: Option<String>,
    pub repairs: u32,
    pub passed: bool,
    /// waiting on the daily Claude limit, a bare go carries on
    pub held: bool,
    /// why the last try failed
    pub failure: String,
    /// the save point taken at go, to tell the judge what changed
    pub save: Option<String>,
    pub changed: Vec<String>,
    /// single file path when the slice targets one file
    pub target_file: Option<std::path::PathBuf>,
    /// every model family that built or attempted to build this slice
    pub built_families: Vec<String>,
    /// model keys already tried in the current turn (one try per model per turn)
    pub tried_in_turn: Vec<String>,
    /// true when Eng.Awni explicitly targeted one builder with @name
    pub pinned_builder: bool,
    /// a team room: its own builders take the first try, in their order
    pub team: bool,
    building: usize,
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
            repairs: 0,
            passed: false,
            held: false,
            failure: String::new(),
            save: None,
            changed: Vec::new(),
            target_file: None,
            built_families: Vec::new(),
            tried_in_turn: Vec::new(),
            pinned_builder: false,
            team: false,
            building: 0,
        }
    }

    /// Who takes the turn for the current stage. Failed repairs climb the cost ladder instead of handing over to the reviewer
    pub fn who(&self) -> &str {
        match self.stage {
            Stage::Build => &self.builders[self.building.min(self.builders.len() - 1)],
            Stage::Plan | Stage::Report => &self.builders[0],
            _ => &self.reviewer,
        }
    }

    pub fn record_built_family(&mut self, family: &str) {
        if !family.is_empty() && !self.built_families.iter().any(|f| f == family) {
            self.built_families.push(family.to_string());
        }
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
            Stage::Plan => format!("{head}\nWrite a short plan for this job. Read what you need, change nothing.\n\nThe job, as agreed in the chat:\n{}", self.job),
            Stage::Review => format!(
                "{head}\nReview this plan before anything is built. Read the project, change nothing. Say what is wrong or missing and how to fix it. \
                 Then write the rubric: the base lines below plus at most five lines this job needs, each one something that can be checked and that Eng.Awni would care about.\n\
                 End with one line: CHECK: the single command that builds and tests the work, or CHECK: none. It runs in {} from the top folder you are in now, so if the app sits in a subfolder, start with cd and its quoted path, then &&\n\n\
                 Base rubric:\n{}\n\nThe job:\n{}\n\nThe plan:\n{}",
                if cfg!(windows) { "Windows cmd" } else { "sh" },
                self.base_rubric,
                self.job,
                self.plan
            ),
            Stage::Build if self.repairs > 0 => format!(
                "{head}\nThe work did not pass. Repair it, change only what is needed, never weaken a test to make it pass.\n\
                 Stage files on disk if needed: `.zwake/stage/plan.md`, `.zwake/stage/rubric.md`.\n\n\
                 Why it failed:\n{}{answered}",
                self.failure
            ),
            Stage::Build => {
                let part = if self.builders.len() > 1 { format!("Do your part, the others in this order do theirs: {}.", self.builders.join(", ")) } else { "Build it.".into() };
                let context = if self.plan.is_empty() { format!("The job:\n{}", self.job) } else { format!("The plan:\n{}{answered}", self.plan) };
                format!("{head}\n{part} Follow the review and meet every rubric line, add the tests it needs. Then say what you did.\n\n{context}\n\nThe review and rubric:\n{}", self.rubric)
            }
            Stage::Score => format!(
                "{head}\n{}Someone built this. Check the real files against every rubric line, trust nothing that was only said. Change nothing. (Plan on disk: `.zwake/stage/plan.md`.)\n\
                 Caches and build output that tools make by themselves never count against it. Fail only what would matter to Eng.Awni. For each line write pass or fail in a few words. End with one line: VERDICT: PASS or VERDICT: FAIL\n\n\
                 The rubric:\n{}{answered}",
                if self.changed.is_empty() { String::new() } else { format!("Files changed since go, start from these and open others only if you must:\n{}\n", self.changed.join("\n")) },
                self.rubric
            ),
            Stage::Report => {
                let result = if self.passed { "It passed.".to_string() } else { format!("It still fails after {REPAIRS} repairs, start with NEED ENG.AWNI. Why:\n{}", self.failure) };
                let unchecked = if self.check.is_none() { " No test command was run, say so." } else { "" };
                let summary: String = self.job.chars().take(400).collect();
                let files = if self.changed.is_empty() { String::new() } else { format!("\n\nChanged files:\n{}", self.changed.join("\n")) };
                format!("Write Eng.Awni a short report about the product in plain words: what works now, what to try, what is left out. No code, no process. {result}{unchecked}\n\nJob:\n{summary}{files}")
            }
            Stage::Check => String::new(),
        }
    }

    fn run(&mut self, stage: Stage) -> Next {
        self.stage = stage;
        self.tried_in_turn.clear();
        Next::Run(self.who().to_string())
    }

    fn repair(&mut self, why: &str) -> Next {
        let chars: Vec<char> = why.chars().collect();
        self.failure = chars[chars.len().saturating_sub(4000)..].iter().collect();
        if self.repairs == REPAIRS {
            return self.run(Stage::Report);
        }
        self.repairs += 1;
        self.building = 0;
        self.run(Stage::Build)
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
                self.run(Stage::Build)
            }
            // a repair is one builder's job, the first build goes through all of them
            Stage::Build if self.repairs == 0 && self.building + 1 < self.builders.len() => {
                self.building += 1;
                self.run(Stage::Build)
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
            Stage::Score => self.repair(reply),
            Stage::Report | Stage::Check => Next::Done,
        }
    }

    /// The check command ended. None: he refused to run it
    pub fn checked(&mut self, passed: Option<bool>, output: &str) -> Next {
        match passed {
            Some(false) => self.repair(&format!("The check command failed:\n{output}")),
            Some(true) => self.run(Stage::Score),
            None => {
                self.check = None;
                self.run(Stage::Score)
            }
        }
    }

    /// His answer to a question, the same stage runs again
    pub fn answered(&mut self, answer: &str) -> Next {
        self.job.push_str(&format!("\nEng.Awni answered: {answer}"));
        Next::Run(self.who().to_string())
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
        assert_eq!(p.checked(Some(false), "again"), Next::Run("sara".into()), "repair climbs the ladder rather than handing over to the judge");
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
        for who in ["sara", "sara", "sara"] {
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
        assert!(repair_prompt.contains("boom") && repair_prompt.contains(".zwake/stage/plan.md") && !repair_prompt.contains("a clock"));
    }
}
