// Provider-neutral agent plug: every provider implements Agent and Zwake calls only this module,
// so adding a new paid, free, local or custom model never touches the pipeline or rules.
use crate::link::{Job, Link};
use crate::team::Kind;
use crate::{claude, gemini};
use std::io;

/// How Zwake enforces doors before an agent's actions run (scenarios A, B, C).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateMode {
    /// The provider calls Zwake before each action so doors gate it directly.
    Hook,
    /// No hook, so Zwake exposes only the tools this role may use.
    Tools,
    /// Neither works; keep the agent to reading and talking until fixed.
    None,
}

pub trait Agent: Send + Sync {
    fn id(&self) -> &str;
    fn gate(&self) -> GateMode;
    /// Hook for Chunk A: every plug forwards `job.system` (the ZWAKE.md core) on every turn.
    fn turn(&self, job: Job, link: &Link) -> io::Result<()>;
}

pub struct ClaudeAgent;

impl Agent for ClaudeAgent {
    fn id(&self) -> &str {
        Kind::Claude.name()
    }

    fn gate(&self) -> GateMode {
        GateMode::Hook
    }

    fn turn(&self, job: Job, link: &Link) -> io::Result<()> {
        claude::turn(job, link)
    }
}

pub struct GeminiAgent;

impl Agent for GeminiAgent {
    fn id(&self) -> &str {
        Kind::Gemini.name()
    }

    // runs with skip permissions, so nothing stands in front of its actions yet
    fn gate(&self) -> GateMode {
        GateMode::None
    }

    fn turn(&self, job: Job, link: &Link) -> io::Result<()> {
        gemini::turn(job, link)
    }
}

#[derive(Default)]
pub struct Registry {
    plugs: Vec<Box<dyn Agent>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, plug: Box<dyn Agent>) {
        self.plugs.retain(|p| p.id() != plug.id());
        self.plugs.push(plug);
    }

    pub fn get(&self, id: &str) -> Option<&dyn Agent> {
        self.plugs.iter().find(|p| p.id() == id).map(Box::as_ref)
    }

    pub fn ids(&self) -> Vec<&str> {
        self.plugs.iter().map(|p| p.id()).collect()
    }

    pub fn run(&self, id: &str, job: Job, link: &Link) -> io::Result<()> {
        match self.get(id) {
            Some(plug) => plug.turn(job, link),
            None => Err(io::Error::other(format!("agent plug '{id}' is not wired yet"))),
        }
    }
}

pub fn default_registry() -> Registry {
    let mut reg = Registry::new();
    reg.register(Box::new(ClaudeAgent));
    reg.register(Box::new(GeminiAgent));
    reg
}

/// Runs one turn through the matching provider plug.
pub fn run(kind: Kind, job: Job, link: &Link) -> io::Result<()> {
    default_registry().run(kind.name(), job, link)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{Event, Msg, Stopper};
    use std::sync::mpsc::channel;

    struct FakeAgent;

    impl Agent for FakeAgent {
        fn id(&self) -> &str {
            "fake"
        }

        fn gate(&self) -> GateMode {
            GateMode::Tools
        }

        fn turn(&self, job: Job, link: &Link) -> io::Result<()> {
            let sys = job.system.unwrap_or_default();
            link.send(Event::Say(format!("{sys}|{}", job.prompt)));
            Ok(())
        }
    }

    #[test]
    fn fake_agent_plugs_in_without_changing_anything_else() {
        let mut reg = default_registry();
        assert_eq!(reg.get("claude").map(Agent::gate), Some(GateMode::Hook));
        assert_eq!(reg.get("gemini").map(Agent::gate), Some(GateMode::None));

        reg.register(Box::new(FakeAgent));
        assert_eq!(reg.get("fake").map(Agent::gate), Some(GateMode::Tools));
        assert!(reg.ids().contains(&"fake"));

        let (tx, rx) = channel();
        let link = Link { who: "fake".into(), tx };
        let job = Job {
            prompt: "hello".into(),
            system: Some("core rules".into()),
            model: None,
            session: None,
            effort: None,
            mcp: false,
            read_only: false,
            cwd: None,
            stop: Stopper::default(),
        };
        reg.run("fake", job, &link).unwrap();
        let Msg::From(who, Event::Say(text)) = rx.recv().unwrap() else {
            panic!("expected Say event from fake agent");
        };
        assert_eq!(who, "fake");
        assert_eq!(text, "core rules|hello");
        assert!(reg.run("unknown", Job { prompt: "x".into(), system: None, model: None, session: None, effort: None, mcp: false, read_only: false, cwd: None, stop: Stopper::default() }, &link).is_err());
    }
}
