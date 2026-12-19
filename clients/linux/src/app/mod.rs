//! `freefall-app`: the Linux desktop app, as the Mac menu-bar app. One
//! session that lives as long as the app, many requests, push to talk (hold
//! the talk shortcut), Live mode, spoken replies, memory, the overlay and the
//! tray. The brain is started with an owner token when none is running.
//!
//! Threads: the session thread owns the [`Client`] (its backends are not
//! `Send`) and takes [`Cmd`]s from one channel; the microphone, shortcuts,
//! tray and terminal send to it. UI events go out on another channel to the
//! overlay and the tray.

pub mod audio;
pub mod hotkey;
pub mod overlay;
pub mod secrets;
pub mod settings;
pub mod tray;
pub mod vad;

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use freefall_client_core::backend::Speaker;
use freefall_client_core::consent::Gate;
use freefall_client_core::memory::{self, MemoryStore};
use freefall_client_core::protocol::Mode;
use freefall_client_core::transport::WsTransport;
use freefall_client_core::ui::UiEvent;
use freefall_client_core::{Client, ClientConfig, brain, disclosure, owner};

use settings::Settings;

/// What the session thread is asked to do.
#[derive(Debug)]
pub enum Cmd {
    /// A typed request.
    Request(String),
    /// Push to talk pressed / released.
    TalkStart,
    TalkEnd,
    /// One 40 ms microphone chunk.
    Audio(Vec<u8>),
    /// Live mode on or off.
    Live(bool),
    /// Stop everything (the tray's Stop, the stop shortcut).
    Stop,
    /// Memory cleared in the tray.
    ClearMemory,
    /// The user's typed answer to a confirmation ("yes" / "no").
    Confirm(bool),
    /// Switch Dry-run / Background / Drive: the session restarts in that mode.
    SetMode(Mode),
    Quit,
}

/// The speaker for the app: replies through speech-dispatcher (when Speak
/// replies is on), the agent's Live voice through the voice player.
struct AppSpeaker {
    replies: Option<Box<dyn Speaker>>,
    /// Live mode is on: the realtime model speaks, so replies stay silent here.
    live: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Speak every reply, not only questions and short ones.
    speak_all: bool,
    voice: audio::VoicePlayer,
}

/// Like Skydive, Freefall mostly answers on screen: it speaks questions,
/// requests for the user (a password, a yes or no) and short replies; longer
/// replies are shown in the bubble only.
pub fn worth_saying(text: &str) -> bool {
    let t = text.trim();
    let lower = t.to_lowercase();
    t.ends_with('?') || lower.contains("yes or no") || lower.contains("password") || t.chars().count() <= 70
}

impl Speaker for AppSpeaker {
    fn say(&mut self, text: &str) {
        if self.live.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        if let Some(r) = self.replies.as_mut()
            && (self.speak_all || worth_saying(text))
        {
            r.say(text);
        }
    }
    fn stop(&mut self) {
        if let Some(r) = self.replies.as_mut() {
            r.stop();
        }
        self.voice.flush();
    }
    fn play_voice(&mut self, pcm: &[u8]) {
        self.voice.play(pcm);
    }
    fn flush_voice(&mut self) {
        self.voice.flush();
    }
    fn speaking(&self) -> bool {
        self.voice.playing() || self.replies.as_ref().is_some_and(|r| r.speaking())
    }
}

/// Run the app until Quit. Returns the exit code.
pub fn main(args: Vec<String>) -> i32 {
    let mut s = Settings::load();
    if let Err(e) = settings::apply_args(&mut s, &args) {
        eprintln!("{e}\n{}", settings::USAGE);
        return 2;
    }
    if let Some(i) = args.iter().position(|a| a == "key") {
        let env = args.get(i + 1).map(String::as_str).unwrap_or("OPENAI_API_KEY");
        return match settings::save_key(env) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
    }
    if args.iter().any(|a| a == "install") {
        let autostart = !args.iter().any(|a| a == "--no-autostart");
        return match settings::install_desktop(autostart) {
            Ok(paths) => {
                for p in paths {
                    eprintln!("wrote {}", p.display());
                }
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
    }
    if args.iter().any(|a| a == "setup") {
        return match settings::setup(&mut s) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        };
    }
    match run(s) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            let log = settings::brain_config_path().with_file_name("brain.log");
            if let Ok(text) = std::fs::read_to_string(&log) {
                let tail: Vec<&str> = text.lines().rev().take(15).collect();
                eprintln!("the brain's last lines ({}):", log.display());
                for l in tail.into_iter().rev() {
                    eprintln!("  {l}");
                }
            }
            1
        }
    }
}

fn run(s: Settings) -> Result<(), String> {
    // The brain: ours, with a fresh owner token, unless one already listens.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // The brain's config follows this app's version (new settings such as the
    // speech hint apply without running setup again).
    if !s.provider.is_empty()
        && let Err(e) = s.save()
    {
        eprintln!("could not refresh the brain settings: {e}");
    }
    let ensured = brain::ensure(&s.brain, brain::linux_python(&exe), brain::START_WAIT, &s.launch())
        .map_err(|e| format!("{e}\n{}", brain::START_HINT))?;
    let _brain = ensured.started; // stops the brain when the app exits

    let (tx, rx) = mpsc::channel::<Cmd>();
    let (ui_tx, ui_rx) = mpsc::channel::<UiEvent>();

    // The overlay and the tray show UI events; the tray also sends commands.
    overlay::start(&s, ui_rx);
    let ui_fanout = tray::start(tx.clone(), &s);

    // Push to talk: the talk shortcut (KDE/GNOME portal on Wayland, a key grab on X11).
    match crate::app::settings::bind_shortcuts(&s, tx.clone()) {
        Ok(note) => eprintln!("{note}"),
        Err(e) => eprintln!("push to talk shortcut not bound ({e}); type requests here, or use the tray's Talk item"),
    }

    let owner_token = ensured.owner_token.or_else(|| owner::from_env(&ensured.url));
    let mut fans: Vec<Sender<UiEvent>> = ui_fanout.into_iter().collect();

    // The panel (the Mac app's popover) when there is a desktop to show it on.
    let gui = s.panel && (std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some());
    let (panel_tx, panel_rx) = mpsc::channel::<UiEvent>();
    if gui {
        fans.push(panel_tx);
    }
    let quit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let url = ensured.url.clone();
    let (session_s, session_tx, session_quit) = (s.clone(), tx.clone(), quit.clone());
    let errors: Vec<Sender<UiEvent>> = fans.clone();
    let session = std::thread::Builder::new()
        .name("freefall-session".into())
        .spawn(move || {
            let mut s = session_s;
            let result = loop {
                match session_loop(
                    &s,
                    &url,
                    owner_token.clone(),
                    session_tx.clone(),
                    &rx,
                    ui_tx.clone(),
                    fans.clone(),
                ) {
                    Ok(End::Mode(mode)) => {
                        s.mode = mode;
                        if let Err(e) = s.save() {
                            eprintln!("could not save the mode: {e}");
                        }
                        eprintln!("switching to {} mode", mode.as_str());
                    }
                    Ok(End::Quit) => break Ok(()),
                    Err(e) => {
                        for f in &errors {
                            let _ = f.send(UiEvent::Error {
                                code: "session".into(),
                                message: e.clone(),
                            });
                        }
                        break Err(e);
                    }
                }
            };
            if result.is_ok() {
                session_quit.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            result
        })
        .map_err(|e| e.to_string())?;

    if gui {
        let (atx, arx) = mpsc::channel::<freefall_desktop::model::Action>();
        let cmds = tx.clone();
        std::thread::spawn(move || {
            use freefall_desktop::model::{Action, PanelMode};
            for a in arx {
                let cmd = match a {
                    Action::Ask(text) => Cmd::Request(text),
                    Action::Talk(true) => Cmd::TalkStart,
                    Action::Talk(false) => Cmd::TalkEnd,
                    Action::SetMode(m) => Cmd::SetMode(match m {
                        PanelMode::DryRun => Mode::DryRun,
                        PanelMode::Background => Mode::Background,
                        PanelMode::Drive => Mode::Drive,
                    }),
                    Action::Stop => Cmd::Stop,
                    Action::Live(on) => Cmd::Live(on),
                    Action::Confirm(yes) => Cmd::Confirm(yes),
                    Action::OpenSettings => {
                        tray::open_setup();
                        continue;
                    }
                    Action::Quit => Cmd::Quit,
                };
                if cmds.send(cmd).is_err() {
                    return;
                }
            }
        });
        let mode = freefall_desktop::model::PanelMode::parse(s.mode.as_str())
            .unwrap_or(freefall_desktop::model::PanelMode::Drive);
        let mut panel = freefall_desktop::panel::Panel::new(
            freefall_desktop::model::PanelModel::new(mode),
            panel_rx,
            atx,
            "Ctrl+Space",
        );
        panel.quit = quit.clone();
        panel.background_ok = s.private_app.is_some();
        tray::set_show_flag(panel.show.clone());
        if let Err(e) = freefall_desktop::panel::run(panel, "Freefall") {
            eprintln!("no panel window ({e}); Freefall keeps running from the tray and terminal");
        } else {
            // The window closed for real: the app quits.
            let _ = tx.send(Cmd::Quit);
        }
    }
    session.join().map_err(|_| "the session thread stopped".to_string())?
}

/// Why a session ended.
enum End {
    Quit,
    /// The user switched mode in the panel: start a new session in it.
    Mode(Mode),
}

/// What the tray needs to know about the session: its state and replies.
pub type UiReceiver = Receiver<UiEvent>;

fn spawn_terminal(tx: Sender<Cmd>) {
    std::thread::Builder::new()
        .name("freefall-terminal".into())
        .spawn(move || {
            use std::io::BufRead;
            eprintln!(
                "Freefall is ready. Hold the talk shortcut and speak, or type a request and press Enter.\n\
                 Commands: :live (Live mode on/off), :stop, :forget (clear memory), :quit"
            );
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                let line = line.trim().to_string();
                let cmd = match line.as_str() {
                    "" => continue,
                    ":quit" | ":q" => Cmd::Quit,
                    ":stop" => Cmd::Stop,
                    ":forget" => Cmd::ClearMemory,
                    ":live" => Cmd::Live(true),
                    ":live off" => Cmd::Live(false),
                    ":talk" => Cmd::TalkStart,
                    ":done" => Cmd::TalkEnd,
                    "y" | "yes" => Cmd::Confirm(true),
                    "n" | "no" => Cmd::Confirm(false),
                    _ => Cmd::Request(line),
                };
                let quit = matches!(cmd, Cmd::Quit);
                if tx.send(cmd).is_err() || quit {
                    break;
                }
            }
        })
        .expect("terminal thread");
}

#[allow(clippy::too_many_arguments)]
fn session_loop(
    s: &Settings,
    url: &str,
    owner_token: Option<String>,
    tx: Sender<Cmd>,
    rx: &Receiver<Cmd>,
    ui_tx: Sender<UiEvent>,
    fans: Vec<Sender<UiEvent>>,
) -> Result<End, String> {
    let mode = s.mode;
    let live_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut real = crate::real_backends(mode, s.private_app.as_deref())?;
    real.backends.speaker = Box::new(AppSpeaker {
        replies: s.speak_replies.then(crate::speech::speaker),
        live: live_flag.clone(),
        speak_all: s.speak_all,
        voice: audio::VoicePlayer::default(),
    });
    let monitor = crate::require_monitor(mode, real.monitor).map_err(|w| crate::with_cause(w, real.monitor_error))?;

    let mut cfg = ClientConfig::new(crate::CLIENT_NAME);
    cfg.owner_token = owner_token;
    cfg.mode = mode;
    let mut gate = Gate::terminal(false).sharing(format!(
        "Freefall is sharing your screen with the brain at {url} while the app runs. Esc twice (on Wayland: the stop shortcut) stops everything."
    ));
    if mode == Mode::Drive {
        gate.check_drive(&mut |l| eprintln!("{l}"))?;
        cfg.drive_consent = true;
    }
    if let Some(name) = &s.private_app {
        cfg.scope = freefall_client_core::privacy::CaptureScope::Private {
            display: 1,
            binding: real.target.ok_or("no target app")?,
            name: name.clone(),
        };
    }
    // Never block on a confirmation: Freefall asks out loud and the user says
    // yes or no (the brain hears it), or types yes / no here.
    cfg.confirm = freefall_client_core::safety::ConfirmPolicy::Defer;
    let t = WsTransport::connect(url, Duration::from_secs(5))?;
    let mut c = Client::new(cfg, t, real.backends);
    c.set_user_monitor(crate::user_monitor(monitor));
    // Tasks the user started become memory (the Mac app's MemoryPolicy:
    // origin "user", when the task becomes active).
    let (remember, task_rx) = mpsc::channel::<String>();
    let fan = fans;
    c.set_ui(Box::new(move |e| {
        if let UiEvent::Task {
            state, title, origin, ..
        } = &e
            && state == "active"
            && origin.as_deref() == Some("user")
        {
            let _ = remember.send(title.clone());
        }
        match &e {
            UiEvent::Transcript { role, text, .. } if role == "user" => eprintln!("heard: {text}"),
            UiEvent::Error { code, message } if code != "audio_busy" => eprintln!("problem ({code}): {message}"),
            _ => {}
        }
        for f in &fan {
            let _ = f.send(e.clone());
        }
        let _ = ui_tx.send(e);
    }));
    let created = c.start(Duration::from_secs(5))?;
    eprintln!("session {} with {}", created.session, created.brain);
    eprintln!("{}", disclosure::line(&created, &disclosure::env_base_url));
    let mut recipients = disclosure::recipients(&created, &disclosure::env_base_url);
    recipients.extend(disclosure::brain_recipient(url));
    gate.check(&recipients, &mut |l| eprintln!("{l}"))?;
    // Typed requests from the terminal, as the Mac popover's ask field. Only
    // now: the questions above (Drive, sharing) read the same terminal.
    static TERMINAL: std::sync::Once = std::sync::Once::new();
    TERMINAL.call_once(|| spawn_terminal(tx.clone()));

    // Memory: the Mac app's store, sent as planner context.
    let mut store = memory::MemoryStore::default_dir().map(MemoryStore::open);
    if s.memory
        && let Some(m) = &store
    {
        c.set_memory(&m.contents.context())?;
    }

    // The microphone: always on for hands-free listening; otherwise only
    // while push to talk is held or Live mode is on.
    let open_mic = || audio::Mic::open(audio::to_session(tx.clone()));
    let mut mic: Option<audio::Mic> = if s.hands_free {
        match open_mic() {
            Ok(m) => {
                eprintln!(
                    "Hands-free: say \"{}\" once to start (for example \"{}, open Brave\"); then just keep \
                     talking, no wake word needed while the conversation goes on (it closes after {} s of \
                     quiet). \"Stop\" always works.",
                    s.wake_words.first().map(String::as_str).unwrap_or("Jarvis"),
                    s.wake_words.first().map(String::as_str).unwrap_or("Jarvis"),
                    s.follow_up_s as u64
                );
                Some(m)
            }
            Err(e) => {
                eprintln!("hands-free listening is off: no microphone ({e})");
                None
            }
        }
    } else {
        None
    };
    // Live on start: the realtime model hears and watches from the first
    // moment, as Skydive does (no wake word: it tells when it is meant).
    if s.live_on_start {
        let _ = tx.send(Cmd::Live(true));
    }
    let mut vad = vad::Vad::default();
    let mut utterance: Vec<Vec<u8>> = Vec::new();
    let mut talking = false;
    let mut live = false;
    let mut last_frame = Instant::now() - Duration::from_secs(10);
    loop {
        // Commands from the tray, terminal, shortcuts and microphone.
        loop {
            match rx.try_recv() {
                Ok(cmd) => match cmd {
                    Cmd::Request(text) => c.send_request(&text, false)?,
                    Cmd::TalkStart if !live && !talking => {
                        c.resume();
                        talking = true;
                        vad.reset();
                        utterance.clear();
                        if mic.is_none() {
                            mic = Some(open_mic()?);
                        }
                        eprintln!("listening... (release the talk shortcut to send)");
                    }
                    Cmd::TalkStart => {}
                    Cmd::Audio(chunk) => {
                        if live && c.speaking() {
                            // The microphone hears Freefall's own voice from
                            // the speakers: send silence so Live does not
                            // take it for the user and cut itself off.
                            c.send_audio(&vec![0u8; chunk.len()])?;
                        } else if live || talking {
                            c.send_audio(&chunk)?;
                        } else if s.hands_free {
                            if c.speaking() {
                                // Never take Freefall's own voice for a request.
                                vad.reset();
                                utterance.clear();
                                continue;
                            }
                            match vad.push(chunk) {
                                vad::Step::Quiet => {}
                                vad::Step::Start(chunks) => utterance = chunks,
                                vad::Step::Continue(chunk) => utterance.push(chunk),
                                vad::Step::Discard => utterance.clear(),
                                vad::Step::End => {
                                    // Only now does any audio leave the app,
                                    // boosted when the microphone is quiet.
                                    vad::normalize(&mut utterance);
                                    for chunk in utterance.drain(..) {
                                        c.send_audio(&chunk)?;
                                    }
                                    c.end_utterance()?;
                                }
                            }
                        }
                    }
                    Cmd::TalkEnd => {
                        if talking {
                            talking = false;
                            c.end_audio(None)?;
                            if !s.hands_free {
                                mic = None;
                            }
                        }
                    }
                    Cmd::Live(on) if on != live => {
                        live = on;
                        live_flag.store(on, std::sync::atomic::Ordering::SeqCst);
                        vad.reset();
                        utterance.clear();
                        if on {
                            c.start_live(s.live_provider.as_deref(), s.live_speak)?;
                            if mic.is_none() {
                                mic = Some(open_mic()?);
                            }
                        } else {
                            c.stop_live()?;
                            if !s.hands_free {
                                mic = None;
                            }
                        }
                    }
                    Cmd::Live(_) => {}
                    Cmd::Stop => {
                        talking = false;
                        vad.reset();
                        utterance.clear();
                        if live {
                            live = false;
                            c.stop_live()?;
                        }
                        if !s.hands_free {
                            mic = None;
                        }
                        c.release_input();
                    }
                    Cmd::Confirm(yes) => {
                        if !c.answer_confirm(yes)? {
                            c.send_request(if yes { "yes" } else { "no" }, false)?;
                        }
                    }
                    Cmd::ClearMemory => {
                        if let Some(m) = store.as_mut() {
                            m.clear()?;
                        }
                        c.set_memory("")?;
                        eprintln!("memory cleared");
                    }
                    Cmd::Quit => {
                        drop(mic);
                        if live {
                            let _ = c.stop_live();
                        }
                        c.release_input();
                        return Ok(End::Quit);
                    }
                    Cmd::SetMode(mode) => {
                        if mode != s.mode {
                            drop(mic);
                            if live {
                                let _ = c.stop_live();
                            }
                            c.release_input();
                            return Ok(End::Mode(mode));
                        }
                    }
                },
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(End::Quit),
            }
        }
        c.poll_user()?;
        if let Some(freefall_client_core::protocol::BrainEvent::Say(say)) = c.pump(Duration::from_millis(40))? {
            eprintln!("Freefall: {}", say.text);
        }
        while let Ok(title) = task_rx.try_recv() {
            if s.memory
                && let Some(m) = store.as_mut()
            {
                m.record(&title, &memory::iso8601_now())?;
                c.set_memory(&m.contents.context())?;
            }
        }
        // Frames: four a second, so the planner sees what an action did at
        // once (the brain only plans on frames that changed or are fresh).
        if last_frame.elapsed() >= Duration::from_millis(250) {
            c.capture_once()?;
            last_frame = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::worth_saying;

    #[test]
    fn questions_requests_and_short_replies_are_spoken() {
        assert!(worth_saying("May I press Return? Say yes or no."));
        assert!(worth_saying("Please type your password, then say done."));
        assert!(worth_saying("Done."));
        assert!(!worth_saying(
            "I opened Brave, went to GitHub, found your three repositories and listed their open pull requests in the notes."
        ));
    }
}
