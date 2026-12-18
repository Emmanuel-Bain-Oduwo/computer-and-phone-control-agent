//! What a desktop UI (overlay, tray, history) shows of a session: the Mac
//! app's `ClientSession` event handlers, without SwiftUI. The session turns
//! brain messages into [`UiEvent`]s; each OS binary draws them.

use serde_json::Value;

/// The companion's state, as the Mac app's `AgentLabel`.
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    /// `computer.label.updated`: Listening, Thinking, Working, Paused, Done...
    Label { label: String, detail: Option<String> },
    /// A spoken or written reply (`say`).
    Say(String),
    /// What the user said, as heard (Live mode, push to talk).
    Transcript { role: String, text: String, last: bool },
    /// Live mode on or off; `error` when it could not start.
    Live { on: bool, error: Option<String> },
    /// Someone is speaking in Live mode; `interrupted` flushes the voice.
    Activity {
        who: String,
        active: bool,
        interrupted: bool,
    },
    /// A drawing for the overlay (`ink.draw`): circle, rect, arrow, line, text, clear.
    Ink(Ink),
    /// The brain asks before an action; the countdown pill.
    Confirm { summary: String, countdown_s: f64 },
    /// A task started, changed or ended; `origin` "user" or "model".
    Task {
        id: String,
        state: String,
        title: String,
        origin: Option<String>,
    },
    /// Where the next action lands (the companion flies there): global points.
    Target { x: f64, y: f64, label: Option<String> },
    /// The brain's error, in its words.
    Error { code: String, message: String },
    /// One action finished, in plain words ("Typed \"Jev\"", "Opened Brave"):
    /// the panel's step list.
    Step { text: String, ok: bool },
}

/// A command line as a step the user reads: "Opened Brave", "Typed \"Jev\"",
/// "Pressed Return", "Clicked". None for lines that are not steps (wait, say,
/// done, note, task, inspect).
pub fn step_text(line: &str) -> Option<String> {
    let l = line.trim();
    let (verb, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
    let rest = rest.trim();
    let quoted = || rest.trim_matches('"').to_string();
    let cap = |s: &str| {
        let mut c = s.chars();
        c.next()
            .map(|f| f.to_uppercase().chain(c).collect::<String>())
            .unwrap_or_default()
    };
    Some(match verb.to_lowercase().as_str() {
        "open" => format!("Opened {}", quoted()),
        "type" if rest.starts_with('#') => {
            let text = rest
                .split_once(char::is_whitespace)
                .map(|(_, t)| t.trim().trim_matches('"'))
                .unwrap_or("");
            format!("Typed \"{text}\"")
        }
        "type" => format!("Typed \"{}\"", quoted()),
        "press" if rest.starts_with('#') => "Pressed a button".into(),
        "press" => format!("Pressed {}", rest.split('+').map(cap).collect::<Vec<_>>().join("+")),
        "click" | "double" => "Clicked".into(),
        "focus" => "Focused a field".into(),
        "scroll" => "Scrolled".into(),
        "drag" => "Dragged".into(),
        "move" => "Moved the pointer".into(),
        _ => return None,
    })
}

/// One overlay drawing, coordinates in global points (the brain maps them).
#[derive(Debug, Clone, PartialEq)]
pub struct Ink {
    pub shape: String,
    pub params: Value,
    pub color: Option<String>,
    pub ttl_ms: Option<u64>,
}

/// The UI events in one brain message, if it carries any. Unknown or
/// malformed messages give none: a UI never breaks the session.
pub fn from_message(kind: &str, data: &Value) -> Vec<UiEvent> {
    let s = |k: &str| data.get(k).and_then(Value::as_str).map(str::to_string);
    let b = |k: &str| data.get(k).and_then(Value::as_bool);
    match kind {
        "computer.label.updated" => s("label")
            .map(|label| UiEvent::Label {
                label,
                detail: s("detail"),
            })
            .into_iter()
            .collect(),
        "say" => s("text").map(UiEvent::Say).into_iter().collect(),
        "live.transcript" => match (s("role"), s("text")) {
            (Some(role), Some(text)) => vec![UiEvent::Transcript {
                role,
                text,
                last: b("final").unwrap_or(true),
            }],
            _ => vec![],
        },
        "live.state" => b("on")
            .map(|on| UiEvent::Live { on, error: s("error") })
            .into_iter()
            .collect(),
        "live.activity" => match (s("who"), b("active")) {
            (Some(who), Some(active)) => vec![UiEvent::Activity {
                who,
                active,
                interrupted: b("interrupted").unwrap_or(false),
            }],
            _ => vec![],
        },
        "ink.draw" => s("shape")
            .map(|shape| {
                UiEvent::Ink(Ink {
                    shape,
                    params: data.get("params").cloned().unwrap_or(Value::Null),
                    color: s("color"),
                    ttl_ms: data.get("ttl_ms").and_then(Value::as_u64),
                })
            })
            .into_iter()
            .collect(),
        "confirm.request" => s("summary")
            .map(|summary| UiEvent::Confirm {
                summary,
                countdown_s: data.get("countdown_s").and_then(Value::as_f64).unwrap_or(30.0),
            })
            .into_iter()
            .collect(),
        "task.updated" => match (s("task_id"), s("state"), s("title")) {
            (Some(id), Some(state), Some(title)) => vec![UiEvent::Task {
                id,
                state,
                title,
                origin: s("origin"),
            }],
            _ => vec![],
        },
        "error" => match (s("code"), s("message")) {
            (Some(code), Some(message)) => vec![UiEvent::Error { code, message }],
            _ => vec![],
        },
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn brain_messages_become_ui_events_and_junk_becomes_nothing() {
        assert_eq!(
            from_message("say", &json!({"text": "Done"})),
            [UiEvent::Say("Done".into())]
        );
        assert_eq!(
            from_message("live.state", &json!({"on": false, "error": "no key"})),
            [UiEvent::Live {
                on: false,
                error: Some("no key".into())
            }]
        );
        let ink = from_message(
            "ink.draw",
            &json!({"shape": "circle", "params": {"x": 1, "y": 2, "r": 3}, "ttl_ms": 900}),
        );
        assert!(matches!(&ink[..], [UiEvent::Ink(i)] if i.shape == "circle" && i.ttl_ms == Some(900)));
        assert_eq!(
            from_message(
                "task.updated",
                &json!({"task_id": "t1", "state": "done", "title": "Open Firefox", "origin": "user"})
            ),
            [UiEvent::Task {
                id: "t1".into(),
                state: "done".into(),
                title: "Open Firefox".into(),
                origin: Some("user".into())
            }]
        );
        assert!(from_message("say", &json!({"text": 3})).is_empty());
        assert!(from_message("ink.draw", &json!({})).is_empty());
        assert!(from_message("clock.report", &json!({})).is_empty());
    }

    #[test]
    fn command_lines_read_as_steps() {
        assert_eq!(step_text("open \"Brave\"").as_deref(), Some("Opened Brave"));
        assert_eq!(step_text("type \"Jev\"").as_deref(), Some("Typed \"Jev\""));
        assert_eq!(step_text("type #4 \"Jev\"").as_deref(), Some("Typed \"Jev\""));
        assert_eq!(step_text("press return").as_deref(), Some("Pressed Return"));
        assert_eq!(step_text("press ctrl+t").as_deref(), Some("Pressed Ctrl+T"));
        assert_eq!(step_text("click 10 20").as_deref(), Some("Clicked"));
        assert_eq!(step_text("wait 500"), None);
        assert_eq!(step_text("done \"ok\""), None);
    }
}
