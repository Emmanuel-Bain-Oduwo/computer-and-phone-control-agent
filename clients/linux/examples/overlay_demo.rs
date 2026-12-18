//! Shows the companion overlay and the tray for a few seconds with sample
//! events (no brain, nothing captured). `cargo run -p freefall-linux --example overlay_demo`
use std::time::Duration;

use freefall_client_core::ui::{Ink, UiEvent};
use freefall_linux::app::{overlay, settings::Settings, tray};

fn main() {
    let s = Settings::default();
    let (tx, rx) = std::sync::mpsc::channel();
    overlay::start(&s, rx);
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
    let tray_ui = tray::start(cmd_tx, &s);
    let send = |e: UiEvent| {
        if let Some(t) = &tray_ui {
            let _ = t.send(e.clone());
        }
        let _ = tx.send(e);
    };
    send(UiEvent::Label {
        label: "Listening".into(),
        detail: None,
    });
    send(UiEvent::Transcript {
        role: "user".into(),
        text: "open Firefox and go to github".into(),
        last: true,
    });
    std::thread::sleep(Duration::from_millis(600));
    send(UiEvent::Label {
        label: "Working".into(),
        detail: None,
    });
    send(UiEvent::Target {
        x: 400.0,
        y: 300.0,
        label: Some("Firefox".into()),
    });
    send(UiEvent::Ink(Ink {
        shape: "rect".into(),
        params: serde_json::json!({"x": 600, "y": 200, "w": 300, "h": 120}),
        color: None,
        ttl_ms: Some(8000),
    }));
    send(UiEvent::Ink(Ink {
        shape: "arrow".into(),
        params: serde_json::json!({"x1": 960, "y1": 500, "x2": 760, "y2": 330}),
        color: Some("#ff3b30".into()),
        ttl_ms: Some(8000),
    }));
    send(UiEvent::Say(
        "Opening Firefox and going to GitHub now. I will ask before I send anything.".into(),
    ));
    send(UiEvent::Confirm {
        summary: "press return (send the message)".into(),
        countdown_s: 20.0,
    });
    let secs: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5);
    std::thread::sleep(Duration::from_secs(secs));
    while let Ok(c) = cmd_rx.try_recv() {
        println!("tray sent: {c:?}");
    }
}
