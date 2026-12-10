//! The Log Keeper page: records both sides of a call, shows the notes, asks for summaries.

use std::time::{Duration, Instant};

use super::*;
use crate::audio::Recorder;
use crate::logkeeper::{Line, Log, Who, clock, cut_point};
use crate::stt::RATE;

const SUMMARY_EVERY: Duration = Duration::from_secs(180);

pub struct Meeting {
    id: u64,
    log: Log,
    /// Present while recording
    live: Option<Live>,
    /// Pieces still being transcribed
    waiting: usize,
    summarizing: bool,
    /// Stopped, and the closing summary is still owed
    closing: bool,
    last_summary: Instant,
}

struct Live {
    started: Instant,
    sides: [(Who, Recorder, Vec<f32>); 2],
}

impl Meeting {
    pub fn recording(&self) -> bool {
        self.live.is_some()
    }

    fn busy(&self) -> bool {
        self.live.is_some() || self.waiting > 0 || self.summarizing || self.closing
    }
}

impl App {
    pub(crate) fn toggle_meeting(&mut self) {
        if self.meeting.as_ref().is_some_and(Meeting::recording) {
            self.stop_meeting();
        } else {
            self.start_meeting();
        }
    }

    fn start_meeting(&mut self) {
        if self.meeting.as_ref().is_some_and(Meeting::busy) {
            self.status = Some(("Still finishing the last log".into(), false));
            return self.redraw();
        }
        if self.model_file().is_empty() {
            return self.fail("No model in the models folder".into());
        }
        let (y, m, d, h, min, sec) = platform::now();
        let log = Log {
            title: format!("Log {y:04}-{m:02}-{d:02} {h:02}:{min:02}"),
            path: self.notes_dir().join(format!("{y:04}-{m:02}-{d:02} {h:02}.{min:02}.{sec:02}.md")),
            ..Log::default()
        };
        if let Err(e) = log.save() {
            return self.fail(e);
        }
        self.meetings += 1;
        let sides = [
            (Who::You, Recorder::start(&self.settings.mic), Vec::new()),
            (Who::Them, Recorder::loopback(), Vec::new()),
        ];
        self.meeting = Some(Meeting {
            id: self.meetings,
            log,
            live: Some(Live { started: Instant::now(), sides }),
            waiting: 0,
            summarizing: false,
            closing: false,
            last_summary: Instant::now(),
        });
        self.status = None;
        let _ = self.jobs.send(Job::Warm);
        self.meeting_label();
        self.redraw();
    }

    fn stop_meeting(&mut self) {
        let Some(meeting) = &mut self.meeting else { return };
        let Some(live) = meeting.live.take() else { return };
        let secs = live.started.elapsed().as_secs();
        meeting.closing = true;
        for (who, recorder, mut audio) in live.sides {
            audio.extend(recorder.stop());
            while let Some(at) = cut_point(&audio) {
                let rest = audio.split_off(at);
                self.send_piece(who, secs, std::mem::replace(&mut audio, rest));
            }
            self.send_piece(who, secs, audio);
        }
        self.meeting_label();
        self.close_meeting();
        self.redraw();
    }

    /// `end` is when the piece ended, in seconds from the start
    fn send_piece(&mut self, who: Who, end: u64, audio: Vec<f32>) {
        if audio.is_empty() {
            return;
        }
        let prompt = self.vocab().prompt();
        let lang = self.settings.lang.clone();
        let Some(meeting) = &mut self.meeting else { return };
        meeting.waiting += 1;
        let secs = end.saturating_sub(audio.len() as u64 / RATE as u64);
        let _ = self.jobs.send(Job::Piece { meeting: meeting.id, who, secs, audio, lang, prompt });
    }

    /// Takes new audio from both sides, called once a second while recording
    pub(crate) fn pump_meeting(&mut self) {
        let Some(Meeting { live: Some(live), last_summary, .. }) = &mut self.meeting else { return };
        let due = last_summary.elapsed() >= SUMMARY_EVERY;
        let secs = live.started.elapsed().as_secs();
        let mut pieces = Vec::new();
        let mut problem = None;
        for (who, recorder, audio) in &mut live.sides {
            problem = problem.or_else(|| recorder.error());
            audio.extend(recorder.drain());
            while let Some(at) = cut_point(audio) {
                let rest = audio.split_off(at);
                pieces.push((*who, std::mem::replace(audio, rest)));
            }
        }
        for (who, audio) in pieces {
            self.send_piece(who, secs, audio);
        }
        // One side failing must be seen, the other keeps recording
        if let Some(e) = problem {
            self.status = Some((e, true));
        }
        if due {
            self.summarize_meeting();
        }
        self.redraw();
    }

    pub(crate) fn summarize_meeting(&mut self) {
        let chosen = self.settings.summary_model.clone();
        let Some(meeting) = &mut self.meeting else { return };
        if meeting.summarizing || meeting.log.covered >= meeting.log.lines.len() {
            return;
        }
        meeting.summarizing = true;
        meeting.last_summary = Instant::now();
        let (id, covered, prompt) = (meeting.id, meeting.log.lines.len(), meeting.log.summary_prompt());
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let model = if chosen.is_empty() { logkeeper::models().into_iter().next() } else { Some(chosen) };
            let result = match model {
                Some(m) => logkeeper::summarize(&m, &prompt),
                None => Err("Open Ollama to get summaries".into()),
            };
            let _ = proxy.send_event(AppEvent::Summary { meeting: id, covered, result });
        });
        self.redraw();
    }

    /// Once everything is transcribed after Stop, asks for the closing summary
    fn close_meeting(&mut self) {
        let Some(meeting) = &mut self.meeting else { return };
        if !meeting.closing || meeting.waiting > 0 || meeting.summarizing {
            return;
        }
        meeting.closing = false;
        self.summarize_meeting();
    }

    pub(crate) fn on_piece(&mut self, id: u64, who: Who, secs: u64, result: Result<String, String>) {
        let vocab = self.vocab();
        let Some(meeting) = self.meeting.as_mut().filter(|m| m.id == id) else { return };
        meeting.waiting = meeting.waiting.saturating_sub(1);
        match result {
            Ok(text) if !text.is_empty() => {
                meeting.log.add(Line { secs, who, text: vocab.apply(&text) });
                if let Err(e) = meeting.log.save() {
                    self.status = Some((e, true));
                }
            }
            Ok(_) => {}
            Err(e) => self.status = Some((e, true)),
        }
        self.close_meeting();
        self.redraw();
    }

    pub(crate) fn on_summary(&mut self, id: u64, covered: usize, result: Result<String, String>) {
        let Some(meeting) = self.meeting.as_mut().filter(|m| m.id == id) else { return };
        meeting.summarizing = false;
        match result {
            Ok(text) => {
                meeting.log.summary = text;
                meeting.log.covered = covered.min(meeting.log.lines.len());
                if let Err(e) = meeting.log.save() {
                    self.status = Some((e, true));
                }
            }
            Err(e) => {
                // Not retried on its own, "Summarise now" tries again
                meeting.closing = false;
                self.status = Some((e, true));
            }
        }
        self.close_meeting();
        self.redraw();
    }

    fn meeting_label(&self) {
        if let Some(item) = &self.meeting_item {
            let on = self.meeting.as_ref().is_some_and(Meeting::recording);
            item.set_text(if on { "Stop Log Keeper" } else { "Start Log Keeper" });
        }
    }

    pub(crate) fn notes_dir(&self) -> PathBuf {
        if self.settings.notes_dir.is_empty() {
            self.store.root.join("data").join("logs")
        } else {
            PathBuf::from(&self.settings.notes_dir)
        }
    }

    pub(crate) fn meeting_rows(&self) -> Vec<Row> {
        let meeting = self.meeting.as_ref();
        let recording = meeting.is_some_and(Meeting::recording);
        let choice = |label: &str, value: &str, action| Row { label: label.into(), value: Value::Choice(value.into()), action: Some(action) };
        let heading = |label: String| Row { label, value: Value::Heading, action: None };
        let plain = |label| Row { label, value: Value::None, action: None };
        // Rows are one line each, so long text is wrapped to the window by an estimate
        let width = self.main.as_ref().map_or(720.0, |w| w.window.inner_size().width as f32 / w.window.scale_factor() as f32);
        let chars = ((width - 250.0) / 7.2).max(20.0) as usize;

        let model = &self.settings.summary_model;
        let mut rows = vec![
            choice(if recording { "Recording both sides" } else { "New log" }, if recording { "Stop" } else { "Start" }, Action::Meeting),
            choice("Summary model", if model.is_empty() { "First in Ollama" } else { model }, Action::SummaryModel),
            choice("Notes folder", "Open", Action::OpenNotes),
        ];
        let Some(m) = meeting else { return rows };
        if m.log.covered < m.log.lines.len() && !m.summarizing {
            rows.push(choice("Summary so far", "Summarise now", Action::Summarize));
        }
        rows.push(heading(if m.summarizing { "Summary (writing…)".into() } else { "Summary".into() }));
        if m.log.summary.is_empty() {
            rows.push(plain("None yet, one comes every 3 minutes and at the end".into()));
        }
        rows.extend(m.log.summary.lines().filter(|l| !l.trim().is_empty()).flat_map(|l| wrap(l, chars)).map(plain));
        let state = match &m.live {
            Some(live) => format!("Transcript, {}", clock(live.started.elapsed().as_secs())),
            None if m.waiting > 0 => "Transcript, finishing…".into(),
            None => "Transcript".into(),
        };
        rows.push(heading(state));
        rows.extend(m.log.lines.iter().flat_map(|l| wrap(&l.show(), chars)).map(plain));
        rows
    }
}

/// Word wrap by character count. A single word longer than a line keeps its own line
fn wrap(text: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match out.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= max => {
                line.push(' ');
                line.push_str(word);
            }
            _ => out.push(word.to_string()),
        }
    }
    out
}
