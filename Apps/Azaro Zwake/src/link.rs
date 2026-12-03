// What an AI adapter tells the screen. Each adapter runs on its own thread so the screen never freezes
use crate::limits::Limit;
use crate::team::Kind;
use ratatui::crossterm::event::KeyEvent;
use serde_json::Value;
use std::sync::mpsc::{Sender, channel};

pub enum Event {
    Session { id: String, model: String },
    Say(String),
    /// A piece of a reply that is still arriving
    Chunk(String),
    Tool { label: String, file: Option<String> },
    Ask { name: String, input: Value, reply: Sender<bool> },
    Note(String),
    /// The saved model was refused
    DropModel,
    Limits(Vec<Limit>),
    Models(Result<Vec<(String, String)>, String>),
    Done(Option<String>),
}

pub enum Msg {
    Key(KeyEvent),
    Redraw,
    From(Kind, Event),
}

pub struct Job {
    pub prompt: String,
    pub model: Option<String>,
    pub session: Option<String>,
}

#[derive(Clone)]
pub struct Link {
    pub who: Kind,
    pub tx: Sender<Msg>,
}

impl Link {
    pub fn send(&self, event: Event) {
        let _ = self.tx.send(Msg::From(self.who, event));
    }

    /// Waits for Eng.Awni. A closed screen counts as no
    pub fn approve(&self, name: &str, input: &Value) -> bool {
        let (reply, answer) = channel();
        self.send(Event::Ask { name: name.into(), input: input.clone(), reply });
        answer.recv().unwrap_or(false)
    }
}
