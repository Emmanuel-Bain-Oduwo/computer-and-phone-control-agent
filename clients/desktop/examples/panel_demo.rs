//! The panel with a sample task (no brain, nothing captured):
//! `cargo run -p freefall-desktop --example panel_demo`
use std::time::Duration;

use freefall_client_core::ui::UiEvent;
use freefall_desktop::model::{PanelMode, PanelModel};
use freefall_desktop::panel::{self, Panel};

fn main() {
    let (tx, rx) = std::sync::mpsc::channel();
    let (atx, arx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let steps = [
            UiEvent::Transcript {
                role: "user".into(),
                text: "search for Jev".into(),
                last: true,
            },
            UiEvent::Task {
                id: "t1".into(),
                state: "active".into(),
                title: "Search for Jev".into(),
                origin: Some("user".into()),
            },
            UiEvent::Label {
                label: "Working".into(),
                detail: None,
            },
            UiEvent::Step {
                text: "Clicked the search field".into(),
                ok: true,
            },
            UiEvent::Step {
                text: "Typed \"Jev\"".into(),
                ok: true,
            },
            UiEvent::Confirm {
                summary: "press Search".into(),
                countdown_s: 30.0,
            },
            UiEvent::Say("Found the search box. I'll press Search when you say yes.".into()),
        ];
        for e in steps {
            let _ = tx.send(e);
            std::thread::sleep(Duration::from_millis(700));
        }
        for a in arx {
            println!("panel action: {a:?}");
        }
    });
    let p = Panel::new(PanelModel::new(PanelMode::Background), rx, atx, "Ctrl+Space");
    panel::run(p, "Freefall").unwrap();
}
