//! The tray icon, as the Mac app's menu-bar item: what Freefall is doing,
//! Talk, Live mode, Stop, Forget memory, Settings (setup in a terminal) and
//! Quit. StatusNotifierItem through ksni: KDE Plasma shows it natively,
//! GNOME with the AppIndicator extension.

use std::sync::mpsc::{self, Sender};

use freefall_client_core::ui::UiEvent;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};

use super::Cmd;
use super::settings::Settings;

struct FreefallTray {
    tx: Sender<Cmd>,
    status: String,
    last_reply: String,
    live: bool,
    talking: bool,
    mode: String,
}

impl ksni::Tray for FreefallTray {
    fn id(&self) -> String {
        "freefall".into()
    }
    fn title(&self) -> String {
        format!("Freefall: {}", self.status)
    }
    fn icon_name(&self) -> String {
        match self.status.as_str() {
            "Listening" => "audio-input-microphone".into(),
            "Thinking" | "Working" => "system-run".into(),
            _ => "input-mouse".into(),
        }
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: format!("Freefall ({})", self.mode),
            description: if self.last_reply.is_empty() {
                self.status.clone()
            } else {
                self.last_reply.clone()
            },
            ..Default::default()
        }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        // A click opens the panel, as the Mac app's menu-bar icon does;
        // without a panel it toggles talking.
        if show_panel() {
            return;
        }
        self.talking = !self.talking;
        let _ = self.tx.send(if self.talking { Cmd::TalkStart } else { Cmd::TalkEnd });
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let send = |cmd: fn() -> Cmd| -> Box<dyn Fn(&mut Self) + Send> {
            Box::new(move |t: &mut Self| drop(t.tx.send(cmd())))
        };
        vec![
            StandardItem {
                label: format!("{} ({})", self.status, self.mode),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Open Freefall".into(),
                icon_name: "window-new".into(),
                activate: Box::new(|_| {
                    show_panel();
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: if self.talking {
                    "Send what I said".into()
                } else {
                    "Talk (or hold Ctrl+Space)".into()
                },
                icon_name: "audio-input-microphone".into(),
                activate: Box::new(|t: &mut Self| {
                    t.talking = !t.talking;
                    let _ = t.tx.send(if t.talking { Cmd::TalkStart } else { Cmd::TalkEnd });
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Live mode (always listening)".into(),
                checked: self.live,
                activate: Box::new(|t: &mut Self| {
                    t.live = !t.live;
                    let _ = t.tx.send(Cmd::Live(t.live));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Stop everything".into(),
                icon_name: "process-stop".into(),
                activate: send(|| Cmd::Stop),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Forget my recent tasks and preferences".into(),
                activate: send(|| Cmd::ClearMemory),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Settings…".into(),
                icon_name: "preferences-system".into(),
                activate: Box::new(|_| open_setup()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit Freefall".into(),
                icon_name: "application-exit".into(),
                activate: send(|| Cmd::Quit),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Settings run `freefall-app setup` in the desktop's terminal.
/// Where the tray asks the panel to show itself ("Open Freefall").
static SHOW: std::sync::OnceLock<std::sync::Arc<std::sync::atomic::AtomicBool>> = std::sync::OnceLock::new();

pub fn set_show_flag(flag: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let _ = SHOW.set(flag);
}

fn show_panel() -> bool {
    match SHOW.get() {
        Some(f) => {
            f.store(true, std::sync::atomic::Ordering::SeqCst);
            true
        }
        None => false,
    }
}

pub fn open_setup() {
    let exe = std::env::current_exe().unwrap_or_else(|_| "freefall-app".into());
    let exe = exe.to_string_lossy().into_owned();
    for (term, flag) in [
        ("konsole", "-e"),
        ("gnome-terminal", "--"),
        ("xfce4-terminal", "-x"),
        ("x-terminal-emulator", "-e"),
    ] {
        if std::process::Command::new(term)
            .args([flag, &exe, "setup"])
            .spawn()
            .is_ok()
        {
            return;
        }
    }
    eprintln!("open a terminal and run: freefall-app setup");
}

/// Start the tray; returns where to send UI events for its status, or None
/// when no tray host runs (the app works without one).
pub fn start(tx: Sender<Cmd>, s: &Settings) -> Option<Sender<UiEvent>> {
    let tray = FreefallTray {
        tx,
        status: "Ready".into(),
        last_reply: String::new(),
        live: false,
        talking: false,
        mode: s.mode.as_str().into(),
    };
    let handle = match tray.spawn() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("no tray icon ({e}); use the terminal and shortcuts");
            return None;
        }
    };
    let (ui_tx, ui_rx) = mpsc::channel::<UiEvent>();
    std::thread::Builder::new()
        .name("freefall-tray".into())
        .spawn(move || {
            for e in ui_rx {
                handle.update(|t| match e {
                    UiEvent::Label { label, .. } => {
                        if label != "Listening" {
                            t.talking = false;
                        }
                        t.status = label;
                    }
                    UiEvent::Say(text) => t.last_reply = text,
                    UiEvent::Live { on, .. } => t.live = on,
                    _ => {}
                });
            }
        })
        .ok()?;
    Some(ui_tx)
}
