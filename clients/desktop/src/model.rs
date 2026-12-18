//! What the Freefall panel shows, as the Mac app's popover: the state
//! ("Waiting for you", "Listening", "Working"...), the mode, the current task
//! with each step, its tick and timing ("Heard "search for Jev"  0.9 s",
//! "Press Search  in 3 s"), the last reply, and recent tasks. Pure: it is
//! fed [`UiEvent`]s and a clock, so it is tested without a window.

use std::time::{Duration, Instant};

use freefall_client_core::ui::UiEvent;

/// What the user asked the panel to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Ask(String),
    /// The microphone button: start or stop talking.
    Talk(bool),
    SetMode(PanelMode),
    Stop,
    /// Live mode on or off (the realtime model hears and watches continuously).
    Live(bool),
    /// The confirmation pill's Now (true) or Cancel (false).
    Confirm(bool),
    OpenSettings,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelMode {
    DryRun,
    Background,
    Drive,
}

impl PanelMode {
    pub const ALL: [PanelMode; 3] = [PanelMode::DryRun, PanelMode::Background, PanelMode::Drive];

    pub fn label(self) -> &'static str {
        match self {
            PanelMode::DryRun => "Dry-run",
            PanelMode::Background => "Background",
            PanelMode::Drive => "Drive",
        }
    }

    pub fn explain(self) -> &'static str {
        match self {
            PanelMode::DryRun => "Shows what it would do. Clicks nothing.",
            PanelMode::Background => "Works inside the target app. Your pointer stays put.",
            PanelMode::Drive => "Uses your mouse and keyboard, like a person. Move the mouse to take over.",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PanelMode::DryRun => "dry-run",
            PanelMode::Background => "background",
            PanelMode::Drive => "drive",
        }
    }

    pub fn parse(s: &str) -> Option<PanelMode> {
        match s {
            "dry-run" => Some(PanelMode::DryRun),
            "background" => Some(PanelMode::Background),
            "drive" => Some(PanelMode::Drive),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepState {
    Done,
    Failed,
    /// Waiting for the user's yes, until this moment.
    Waiting(Instant),
    /// Still to come.
    Next,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub text: String,
    pub state: StepState,
    /// How long it took (done steps).
    pub took: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub started: Instant,
    pub ended: Option<Instant>,
    pub steps: Vec<Step>,
    pub state: String,
}

impl Task {
    pub fn elapsed(&self, now: Instant) -> Duration {
        self.ended.unwrap_or(now).saturating_duration_since(self.started)
    }
}

#[derive(Debug, Clone)]
pub struct PanelModel {
    /// "Waiting for you", "Listening", "Thinking", "Working", "Paused", "Done"...
    pub status: String,
    pub mode: PanelMode,
    pub talking: bool,
    pub live: bool,
    pub task: Option<Task>,
    pub recent: Vec<(String, String)>,
    pub reply: Option<String>,
    pub heard: Option<String>,
    pub error: Option<String>,
    /// When the last step happened, so the next one gets its duration.
    last_step_at: Option<Instant>,
}

impl PanelModel {
    pub fn new(mode: PanelMode) -> Self {
        PanelModel {
            status: "Waiting for you".into(),
            mode,
            talking: false,
            live: false,
            task: None,
            recent: Vec::new(),
            reply: None,
            heard: None,
            error: None,
            last_step_at: None,
        }
    }

    fn push_step(&mut self, text: String, state: StepState, now: Instant) {
        let took = self.last_step_at.map(|t| now.saturating_duration_since(t));
        self.last_step_at = Some(now);
        if let Some(task) = self.task.as_mut() {
            // A waiting step that is now answered is replaced, not repeated.
            if let Some(last) = task.steps.last_mut()
                && matches!(last.state, StepState::Waiting(_))
            {
                last.state = state;
                last.took = took;
                last.text = text;
                return;
            }
            task.steps.push(Step { text, state, took });
        }
    }

    pub fn apply(&mut self, e: UiEvent, now: Instant) {
        match e {
            UiEvent::Label { label, .. } => {
                self.status = match label.as_str() {
                    "Paused" | "Idle" | "Ready" => "Waiting for you".into(),
                    _ => label,
                };
                if self.status != "Listening" {
                    self.talking = false;
                }
            }
            UiEvent::Task { id, state, title, .. } => {
                let same = self.task.as_ref().is_some_and(|t| t.id == id);
                if state == "active" && !same {
                    if let Some(old) = self.task.take() {
                        self.recent.insert(0, (old.title, old.state));
                        self.recent.truncate(8);
                    }
                    let heard = self.heard.take();
                    self.task = Some(Task {
                        id,
                        title: title.clone(),
                        started: now,
                        ended: None,
                        steps: Vec::new(),
                        state: state.clone(),
                    });
                    self.last_step_at = Some(now);
                    if let Some(h) = heard {
                        self.push_step(format!("Heard \"{h}\""), StepState::Done, now);
                    }
                } else if let Some(t) = self.task.as_mut().filter(|t| t.id == id) {
                    t.state = state.clone();
                    if matches!(state.as_str(), "done" | "stopped") {
                        t.ended = Some(now);
                    }
                }
            }
            UiEvent::Transcript { role, text, .. } if role == "user" => self.heard = Some(text),
            UiEvent::Transcript { text, .. } | UiEvent::Say(text) => self.reply = Some(text),
            UiEvent::Step { text, ok } => {
                self.push_step(text, if ok { StepState::Done } else { StepState::Failed }, now);
            }
            UiEvent::Confirm { summary, countdown_s } => {
                let until = now + Duration::from_secs_f64(countdown_s.clamp(1.0, 120.0));
                if let Some(task) = self.task.as_mut() {
                    task.steps.push(Step {
                        text: capitalize(&summary),
                        state: StepState::Waiting(until),
                        took: None,
                    });
                }
            }
            UiEvent::Live { on, error } => {
                self.live = on;
                self.error = error;
            }
            UiEvent::Error { message, .. } => self.error = Some(message),
            _ => {}
        }
    }

    /// The confirmation waiting, with the seconds left.
    pub fn waiting(&self, now: Instant) -> Option<(String, u64)> {
        let step = self.task.as_ref()?.steps.last()?;
        match step.state {
            StepState::Waiting(until) => Some((step.text.clone(), until.saturating_duration_since(now).as_secs())),
            _ => None,
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spoken_task_shows_its_steps_timings_and_the_waiting_confirmation() {
        let t0 = Instant::now();
        let mut m = PanelModel::new(PanelMode::Background);
        m.apply(
            UiEvent::Transcript {
                role: "user".into(),
                text: "search for Jev".into(),
                last: true,
            },
            t0,
        );
        m.apply(
            UiEvent::Task {
                id: "t1".into(),
                state: "active".into(),
                title: "Search for Jev".into(),
                origin: Some("user".into()),
            },
            t0 + Duration::from_millis(900),
        );
        m.apply(
            UiEvent::Label {
                label: "Working".into(),
                detail: None,
            },
            t0 + Duration::from_millis(900),
        );
        m.apply(
            UiEvent::Step {
                text: "Clicked the search field".into(),
                ok: true,
            },
            t0 + Duration::from_millis(2000),
        );
        m.apply(
            UiEvent::Step {
                text: "Typed \"Jev\"".into(),
                ok: true,
            },
            t0 + Duration::from_millis(2800),
        );
        m.apply(
            UiEvent::Confirm {
                summary: "press Search".into(),
                countdown_s: 3.0,
            },
            t0 + Duration::from_millis(2800),
        );
        let task = m.task.as_ref().unwrap();
        let texts: Vec<&str> = task.steps.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Heard \"search for Jev\"",
                "Clicked the search field",
                "Typed \"Jev\"",
                "Press Search"
            ]
        );
        assert_eq!(task.steps[1].took, Some(Duration::from_millis(1100)));
        assert_eq!(m.status, "Working");
        assert_eq!(
            m.waiting(t0 + Duration::from_millis(2800)),
            Some(("Press Search".into(), 3))
        );
        // The answer replaces the waiting step.
        m.apply(
            UiEvent::Step {
                text: "Pressed Search".into(),
                ok: true,
            },
            t0 + Duration::from_secs(4),
        );
        assert_eq!(m.task.as_ref().unwrap().steps.len(), 4);
        assert!(m.waiting(t0 + Duration::from_secs(4)).is_none());
        // Done ends the clock; a new task moves this one to Recent.
        m.apply(
            UiEvent::Task {
                id: "t1".into(),
                state: "done".into(),
                title: "Search for Jev".into(),
                origin: None,
            },
            t0 + Duration::from_secs(5),
        );
        assert_eq!(
            m.task.as_ref().unwrap().elapsed(t0 + Duration::from_secs(60)),
            Duration::from_millis(4100)
        );
        m.apply(
            UiEvent::Task {
                id: "t2".into(),
                state: "active".into(),
                title: "Open Brave".into(),
                origin: None,
            },
            t0 + Duration::from_secs(70),
        );
        assert_eq!(m.recent[0], ("Search for Jev".into(), "done".into()));
    }

    #[test]
    fn modes_round_trip() {
        for m in PanelMode::ALL {
            assert_eq!(PanelMode::parse(m.as_str()), Some(m));
        }
    }
}
