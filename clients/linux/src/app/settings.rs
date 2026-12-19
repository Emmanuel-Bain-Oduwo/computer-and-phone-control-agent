//! The Linux app's settings, setup and shortcuts: the Mac app's onboarding,
//! Settings window and talk shortcut.
//!
//! Settings live in `~/.freefall/linux-app.json` (0600). The brain the app
//! starts reads its own config, `~/.freefall/brain.toml`, never the
//! `~/.config/freefall/config.toml` another Freefall may use. Keys live in the
//! desktop keyring ([`super::secrets`]) and reach only that brain.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};

use freefall_client_core::brain::Launch;
use freefall_client_core::protocol::Mode;

use super::Cmd;

pub const USAGE: &str = "usage: freefall-app [setup | install [--no-autostart]] [--mode drive|background|guide|dry-run] [--private APP] \
[--brain URL] [--no-overlay] [--no-speak] [--no-memory] [--push-to-talk] [--wake jarvis,computer] [--live] | key OPENAI_API_KEY";

/// The talk shortcut (hold to speak) and the Live toggle, as the Mac's ⌃Space.
pub const TALK_ID: &str = "freefall-talk";
pub const TALK_TRIGGER: &str = "CTRL+space";
pub const LIVE_ID: &str = "freefall-live";
pub const LIVE_TRIGGER: &str = "CTRL+SHIFT+space";
/// After "Jarvis" wakes it, the conversation stays open this long after the
/// last request or reply: follow-ups need no wake word.
pub const CONVERSATION_S: f64 = 180.0;
/// Live mode on OpenAI's realtime model (the closest to Skydive an API key
/// gets; `gpt-realtime-2.1-mini` is the cheaper choice).
pub const OPENAI_LIVE: &str = "openai-realtime:gpt-realtime-2.1";
/// What finds "the search box" on screen for Live when Live runs on OpenAI:
/// the cheapest OpenAI vision model, about 1-1.5 s a target.
pub const OPENAI_GROUNDER: &str = "openai:gpt-6-luna";
/// The keys Freefall can keep in the keyring (`freefall-app key NAME`).
pub const KEY_VARIABLES: [&str; 6] = [
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "OPENROUTER_API_KEY",
    "DEEPSEEK_API_KEY",
    "OVH_AI_ENDPOINTS_ACCESS_TOKEN",
];

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    #[serde(with = "mode_str")]
    pub mode: Mode,
    /// Private mode: only this app is captured and acted on.
    pub private_app: Option<String>,
    pub brain: String,
    pub speak_replies: bool,
    /// Speak every reply aloud (off: only questions, requests and short replies).
    pub speak_all: bool,
    pub memory: bool,
    pub overlay: bool,
    /// The Freefall panel window (off: tray, shortcuts and terminal only).
    pub panel: bool,
    /// The planner, as the brain names it (`openai-compatible:Model`, `anthropic:...`).
    pub provider: String,
    /// The server for `openai-compatible:` models (OVHcloud AI Endpoints and others).
    pub base_url: Option<String>,
    /// The environment variable the planner's key is kept under.
    pub key_env: String,
    /// Speech to text for push to talk (`openai-compatible:whisper-large-v3-turbo`, `parakeet:v3`).
    pub stt: String,
    /// Live mode's realtime model; None for the brain's default.
    pub live_provider: Option<String>,
    /// Live mode speaks back.
    pub live_speak: bool,
    /// Start in Live mode (the realtime model hears and watches continuously,
    /// like Skydive) instead of wake-word listening.
    pub live_on_start: bool,
    /// Hands-free: the microphone stays on and Freefall acts when called by
    /// a wake word. Off: hold the talk shortcut instead.
    pub hands_free: bool,
    /// The names that wake Freefall ("Jarvis, open Firefox").
    pub wake_words: Vec<String>,
    /// Seconds after Freefall speaks in which no wake word is needed.
    pub follow_up_s: f64,
    /// The language the user speaks (ISO 639-1), for speech to text.
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: Mode::Guide,
            private_app: None,
            brain: freefall_client_core::protocol::DEFAULT_BRAIN_URL.into(),
            speak_replies: true,
            speak_all: false,
            memory: true,
            overlay: true,
            panel: true,
            provider: String::new(),
            base_url: None,
            key_env: String::new(),
            stt: String::new(),
            live_provider: None,
            live_speak: true,
            live_on_start: false,
            hands_free: true,
            wake_words: vec![
                "jarvis".into(),
                "freefall".into(),
                "free fall".into(),
                "hey computer".into(),
            ],
            follow_up_s: CONVERSATION_S,
            language: "en".into(),
        }
    }
}

mod mode_str {
    use freefall_client_core::protocol::Mode;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(m: &Mode, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(m.as_str())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Mode, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Mode::parse(&s).unwrap_or(Mode::Guide))
    }
}

fn dir() -> PathBuf {
    freefall_client_core::memory::MemoryStore::default_dir().unwrap_or_else(|| PathBuf::from(".freefall"))
}

pub fn path() -> PathBuf {
    dir().join("linux-app.json")
}

pub fn brain_config_path() -> PathBuf {
    dir().join("brain.toml")
}

impl Settings {
    pub fn load() -> Settings {
        let mut s: Settings = std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        // The first versions kept the conversation open for only 30 s.
        if s.follow_up_s <= 30.0 {
            s.follow_up_s = CONVERSATION_S;
        }
        s
    }

    pub fn save(&self) -> Result<(), String> {
        write_private(&path(), &serde_json::to_string_pretty(self).map_err(|e| e.to_string())?)?;
        write_private(&brain_config_path(), &self.brain_toml())
    }

    /// The brain's config: the planner, its server and key variable, speech
    /// to text. Values are TOML basic strings, escaped.
    pub fn brain_toml(&self) -> String {
        let q = |v: &str| format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
        let mut out = String::from("# Written by freefall-app setup. Keys are not here: they are in your keyring.\n");
        if !self.provider.is_empty() {
            out += &format!("provider = {}\n", q(&self.provider));
        }
        if !self.stt.is_empty() {
            out += &format!("stt = {}\n", q(&self.stt));
        }
        if !self.language.is_empty() {
            // Speech to text guesses the language of unclear audio wrongly
            // (Italian, Japanese) unless told which one the user speaks.
            out += &format!("stt_language = {}\n", q(&self.language));
        }
        if self.provider.starts_with("openai-compatible:") {
            out += "reasoning_effort = \"none\"\n";
        }
        if let Some(live) = &self.live_provider {
            out += &format!("live_provider = {}\n", q(live));
            if live.starts_with("openai") {
                out += &format!("grounder = {}\n", q(OPENAI_GROUNDER));
            }
        }
        if self.provider.starts_with("chatgpt:") {
            // The planner runs through the Codex CLI on the ChatGPT plan: the
            // lightest reasoning is the fastest for clicking.
            out += "codex_effort = \"low\"\n";
        }
        if !self.wake_words.is_empty() {
            let words: Vec<String> = self.wake_words.iter().map(|w| q(w)).collect();
            out += &format!("wake_words = [{}]\n", words.join(", "));
            out += &format!("stt_prompt = {}\n", q(&stt_prompt(&self.wake_words)));
        }
        out += &format!("follow_up_s = {:.1}\n", self.follow_up_s.clamp(0.0, 600.0));
        // Long memory: earlier tasks with their steps, for the whole session and
        // across restarts (data_dir/context-history.jsonl); long tasks are not cut
        // off after two minutes or ten turns.
        out += "context_file = true\ntask_history = 30\nhistory_ttl_s = 0\nhistory_steps = 25\n";
        out += "steps_in_context = 40\nmax_turns = 40\nmax_seconds = 1800.0\n";
        // Where the long memory and the timing logs (speed checks) live.
        let data = dir();
        out += &format!("data_dir = {}\n", q(&data.to_string_lossy()));
        out += &format!(
            "log_sessions = true\nruns_dir = {}\n",
            q(&data.join("runs").to_string_lossy())
        );
        // The OpenAI-compatible server (OVH) may serve the planner, speech to
        // text, or both.
        let compatible = self.provider.starts_with("openai-compatible:") || self.stt.starts_with("openai-compatible:");
        if let Some(url) = self.base_url.as_ref().filter(|_| compatible) {
            out += &format!("\n[base_urls]\nopenai-compatible = {}\n", q(url));
        }
        if !self.key_env.is_empty() && compatible {
            out += &format!("\n[keys]\nopenai-compatible = {}\n", q(&self.key_env));
        }
        out
    }

    /// The brain's launch: its own config and the keys from the keyring.
    pub fn launch(&self) -> Launch {
        let mut launch = Launch {
            args: vec!["--config".into(), brain_config_path().to_string_lossy().into_owned()],
            env: Vec::new(),
            log: Some(dir().join("brain.log")),
        };
        // Every key saved in the keyring goes to the brain: the planner's,
        // speech to text's and Live mode's may be different companies.
        let keyring = super::secrets::Keyring::connect();
        let mut wanted: Vec<&str> = KEY_VARIABLES.to_vec();
        if !self.key_env.is_empty() && !wanted.contains(&self.key_env.as_str()) {
            wanted.push(&self.key_env);
        }
        match &keyring {
            Ok(k) => {
                for env in wanted {
                    if std::env::var_os(env).is_some() {
                        continue;
                    }
                    if let Ok(Some(key)) = k.get(env) {
                        launch.env.push((env.to_string(), key));
                    }
                }
            }
            Err(err) => eprintln!("{err}"),
        }
        if !self.key_env.is_empty()
            && !launch.env.iter().any(|(k, _)| k == &self.key_env)
            && std::env::var_os(&self.key_env).is_none()
        {
            eprintln!("no key saved for {}: run freefall-app setup", self.key_env);
        }
        launch
    }
}

/// Words speech to text should expect: the wake word and common requests, so
/// "Jarvis, open Brave" is not heard as "Narvis, open brain".
pub fn stt_prompt(wake_words: &[String]) -> String {
    let wake = wake_words.first().map(String::as_str).unwrap_or("jarvis");
    let mut w = wake.chars();
    let wake: String = w
        .next()
        .map(|c| c.to_uppercase().chain(w).collect())
        .unwrap_or_default();
    // Only the names: example sentences here come back as what was "said"
    // when the audio is unclear ("open your email" twelve times).
    format!("{wake}. Brave.")
}

fn write_private(path: &std::path::Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(parent) = path.parent()
        && !parent.is_dir()
    {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Apply command-line flags; on an error the settings stay as they were.
pub fn apply_args(settings: &mut Settings, args: &[String]) -> Result<(), String> {
    let mut s = settings.clone();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "setup" | "install" | "--no-autostart" => {}
            "key" => {
                let _ = value()?;
            }
            "--live" => {
                s.live_on_start = true;
                if s.live_provider.is_none() {
                    s.live_provider = Some(OPENAI_LIVE.into());
                }
            }
            "--mode" => {
                s.mode = Mode::parse(&value()?).ok_or("mode is drive, background, guide or dry-run")?;
            }
            "--private" => s.private_app = Some(value()?),
            "--brain" => s.brain = value()?,
            "--no-overlay" => s.overlay = false,
            "--no-panel" => s.panel = false,
            "--no-speak" => s.speak_replies = false,
            "--no-memory" => s.memory = false,
            "--push-to-talk" => s.hands_free = false,
            "--wake" => {
                s.wake_words = value()?
                    .split(',')
                    .map(|w| w.trim().to_lowercase())
                    .filter(|w| !w.is_empty())
                    .collect()
            }
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if s.mode == Mode::Background && s.private_app.is_none() {
        return Err("background mode acts on one app: add --private APP (or use drive mode)".into());
    }
    *settings = s;
    Ok(())
}

/// The models offered in setup: (label, provider, base URL, key variable, speech to text).
pub const PRESETS: [(&str, &str, Option<&str>, &str, &str); 7] = [
    (
        "GPT-6.1 Terra on your ChatGPT plan (the computer-use model Skydive uses; signs in with Codex)",
        "chatgpt:gpt-6.1-terra",
        // Speech to text stays on OVH Whisper: the ChatGPT plan has no
        // transcription service other apps can use.
        Some("https://oai.endpoints.kepler.ai.cloud.ovh.net/v1"),
        "OVH_AI_ENDPOINTS_ACCESS_TOKEN",
        "openai-compatible:whisper-large-v3-turbo",
    ),
    (
        "DeepSeek V4.1 Flash on OVHcloud AI Endpoints",
        "openai-compatible:DeepSeek-V4.1-Flash-1017",
        Some("https://oai.endpoints.kepler.ai.cloud.ovh.net/v1"),
        "OVH_AI_ENDPOINTS_ACCESS_TOKEN",
        "openai-compatible:whisper-large-v3-turbo",
    ),
    (
        "Claude (Anthropic)",
        "anthropic:claude-sonnet-5-5",
        None,
        "ANTHROPIC_API_KEY",
        "parakeet:v3",
    ),
    (
        "OpenRouter (any model)",
        "openrouter:anthropic/claude-haiku-5.5",
        None,
        "OPENROUTER_API_KEY",
        "parakeet:v3",
    ),
    (
        "Google Gemini",
        "gemini:gemini-3.1-flash-lite",
        None,
        "GEMINI_API_KEY",
        "gemini:gemini-3.1-flash-lite",
    ),
    (
        "DeepSeek",
        "deepseek:deepseek-flash",
        None,
        "DEEPSEEK_API_KEY",
        "deepseek:asr",
    ),
    (
        "A model on this computer (Ollama, no key)",
        "ollama:qwen3-vl",
        None,
        "",
        "parakeet:v3",
    ),
];

fn ask(q: &str) -> Result<String, String> {
    use std::io::{BufRead, Write};
    eprint!("{q}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    Ok(line.trim().to_string())
}

fn yes(q: &str, default: bool) -> Result<bool, String> {
    let a = ask(&format!("{q} [{}] ", if default { "Y/n" } else { "y/N" }))?.to_lowercase();
    Ok(if a.is_empty() { default } else { a.starts_with('y') })
}

/// The onboarding, in the terminal: model, key (to the keyring), mode, voice.
pub fn setup(s: &mut Settings) -> Result<(), String> {
    eprintln!(
        "Freefall setup. Nothing is sent anywhere until you start the app and accept.\n\nPick the model that sees your screen and plans:"
    );
    for (i, p) in PRESETS.iter().enumerate() {
        eprintln!("  {}. {}", i + 1, p.0);
    }
    let pick: usize = ask("Number [1]: ")?.parse().unwrap_or(1);
    let (_, provider, base, key_env, stt) = PRESETS.get(pick.saturating_sub(1)).copied().unwrap_or(PRESETS[0]);
    s.provider = provider.into();
    s.base_url = base.map(str::to_string);
    s.key_env = key_env.into();
    s.stt = stt.into();
    if provider.starts_with("chatgpt:") {
        let signed_in = codex_path()
            .and_then(|codex| {
                std::process::Command::new(codex)
                    .args(["login", "status"])
                    .output()
                    .ok()
            })
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("Logged in"));
        if signed_in {
            eprintln!("Codex is signed in with your ChatGPT account.");
        } else {
            eprintln!(
                "Codex is not signed in: run `codex login` and choose Sign in with ChatGPT, then start Freefall."
            );
        }
        eprintln!("Speech to text still needs your OVH key (the ChatGPT plan has no transcription for other apps).");
    }
    if !key_env.is_empty() {
        let key = rpassword_like(&format!(
            "Paste the {key_env} key (hidden, Enter to keep the saved one): "
        ))?;
        if !key.is_empty() {
            super::secrets::Keyring::connect()?.set(key_env, &key)?;
            eprintln!("Saved in your keyring.");
        }
    }
    eprintln!(
        "\nModes: guide (explains and points, never clicks), drive (uses your real mouse and keyboard), dry-run (plans only)."
    );
    let mode = ask("Mode [drive]: ")?;
    s.mode = Mode::parse(if mode.is_empty() { "drive" } else { &mode }).ok_or("unknown mode")?;
    if s.mode == Mode::Background {
        s.private_app = Some(ask("Which app (for example firefox): ")?);
    }
    s.hands_free = yes(
        "Hands-free: keep the microphone on and act when you say the wake word?",
        true,
    )?;
    if s.hands_free {
        let w = ask("Wake word [jarvis]: ")?.to_lowercase();
        if !w.is_empty() {
            s.wake_words = vec![w];
        }
    }
    s.speak_replies = yes("Speak replies out loud?", true)?;
    s.memory = yes(
        "Remember your recent tasks and stated preferences (kept in ~/.freefall)?",
        true,
    )?;
    s.overlay = yes("Show the on-screen companion?", true)?;
    s.save()?;
    let autostart = yes("Add Freefall to your app menu and start it when you log in?", true)?;
    match install_desktop(autostart) {
        Ok(_) => eprintln!(
            "Freefall is in your app menu{}.",
            if autostart { " and starts at login" } else { "" }
        ),
        Err(e) => eprintln!("could not add the app menu entry: {e}"),
    }
    eprintln!(
        "\nDone. Start Freefall with: freefall-app\nHands-free: say the wake word, then your request. Or hold {TALK_TRIGGER} to talk; {LIVE_TRIGGER} turns Live mode on and off."
    );
    Ok(())
}

/// Freefall's drop, for the app menu (SVG: every desktop scales it).
pub const ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128">
<path d="M14 14 L79.2 24 A46 46 0 1 1 24 79.2 Z" fill="#F05A28"/>
<circle cx="56" cy="56" r="12" fill="#F69A7C"/>
</svg>
"##;

/// Put Freefall in the app menu (with its icon) and, if asked, start it at
/// login: ~/.local/share/applications/freefall.desktop, the icon in the hicolor
/// theme, ~/.config/autostart/freefall.desktop. The window's app id
/// ("freefall") matches the entry, so the taskbar shows the same icon.
pub fn install_desktop(autostart: bool) -> Result<Vec<PathBuf>, String> {
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("no HOME")?;
    let exe = home.join(".local/bin/freefall-app");
    let exe = if exe.exists() {
        exe
    } else {
        std::env::current_exe().map_err(|e| e.to_string())?
    };
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let icon = data.join("icons/hicolor/scalable/apps/freefall.svg");
    let entry = data.join("applications/freefall.desktop");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Freefall\nGenericName=Voice and screen agent\n\
         Comment=Talk, it clicks: control your computer by voice\nExec=\"{}\"\nIcon=freefall\nTerminal=false\n\
         Categories=Utility;Accessibility;\nStartupWMClass=freefall\nKeywords=jarvis;voice;agent;assistant;\n",
        exe.display()
    );
    let mut written = Vec::new();
    for (path, body) in [(&icon, ICON_SVG.to_string()), (&entry, text.clone())] {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(path, body).map_err(|e| format!("{}: {e}", path.display()))?;
        written.push(path.clone());
    }
    let auto = config.join("autostart/freefall.desktop");
    if autostart {
        std::fs::create_dir_all(auto.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&auto, text).map_err(|e| format!("{}: {e}", auto.display()))?;
        written.push(auto);
    } else {
        let _ = std::fs::remove_file(&auto);
    }
    // Let the menu notice the new entry now (KDE: kbuildsycoca; others watch the folder).
    for refresh in [["kbuildsycoca6", "--noincremental"], ["update-desktop-database", ""]] {
        let mut c = std::process::Command::new(refresh[0]);
        if !refresh[1].is_empty() {
            c.arg(refresh[1]);
        }
        let _ = c
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    Ok(written)
}

/// The Codex CLI where it is usually installed (npm under ~/.nvm, ~/.local/bin,
/// /usr/local/bin...), as the brain looks for it: a terminal opened from the
/// desktop often has no nvm folder on its PATH.
pub fn codex_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let mut dirs = vec![
        home.join(".local/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".npm-global/bin"),
        home.join(".bun/bin"),
        home.join(".volta/bin"),
        PathBuf::from("/usr/bin"),
    ];
    if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        let mut nvm: Vec<PathBuf> = entries.flatten().map(|e| e.path().join("bin")).collect();
        nvm.sort();
        nvm.reverse();
        dirs.extend(nvm);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join("codex")).find(|p| p.is_file())
}

/// Save a key in the keyring: `freefall-app key OPENAI_API_KEY`. Typed hidden.
pub fn save_key(env: &str) -> Result<(), String> {
    if !KEY_VARIABLES.contains(&env) {
        return Err(format!("unknown key {env}; known: {}", KEY_VARIABLES.join(", ")));
    }
    let key = rpassword_like(&format!("Paste your {env} (hidden) and press Enter: "))?;
    if key.is_empty() {
        return Err("nothing was pasted; the key was not changed".into());
    }
    super::secrets::Keyring::connect()?.set(env, &key)?;
    eprintln!("Saved {env} in your keyring. It goes only to the brain Freefall starts.");
    Ok(())
}

/// Read a line without echo (stty), for keys.
fn rpassword_like(q: &str) -> Result<String, String> {
    let quiet = std::process::Command::new("stty")
        .arg("-echo")
        .status()
        .is_ok_and(|s| s.success());
    let answer = ask(q);
    if quiet {
        let _ = std::process::Command::new("stty").arg("echo").status();
        eprintln!();
    }
    answer.map(|a| a.split_whitespace().collect())
}

/// Bind push to talk and the Live toggle. Wayland: the GlobalShortcuts
/// portal (KDE, GNOME 48+); X11: a key grab on the root window.
pub fn bind_shortcuts(_s: &Settings, tx: Sender<Cmd>) -> Result<String, String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if wayland {
        let (stx, srx) = std::sync::mpsc::channel();
        let bound = crate::portal_dbus::start_app_shortcuts(
            &[
                (TALK_ID, "Freefall: push to talk (hold)", TALK_TRIGGER),
                (LIVE_ID, "Freefall: Live mode on/off", LIVE_TRIGGER),
            ],
            stx,
        )?;
        forward(srx, tx);
        let keys: Vec<String> = bound.iter().map(|(id, t)| format!("{id} = {t}")).collect();
        Ok(format!("shortcuts bound: {}", keys.join(", ")))
    } else {
        let (stx, srx) = std::sync::mpsc::channel();
        super::hotkey::grab_x11(stx)?;
        forward(srx, tx);
        Ok(format!(
            "shortcuts bound: hold {TALK_TRIGGER} to talk, {LIVE_TRIGGER} for Live mode"
        ))
    }
}

fn forward(srx: std::sync::mpsc::Receiver<crate::portal_dbus::ShortcutEvent>, tx: Sender<Cmd>) {
    std::thread::spawn(move || {
        let mut live = false;
        for ev in srx {
            let cmd = match (ev.id.as_str(), ev.pressed) {
                (TALK_ID, true) => Cmd::TalkStart,
                (TALK_ID, false) => Cmd::TalkEnd,
                (LIVE_ID, true) => {
                    live = !live;
                    Cmd::Live(live)
                }
                _ => continue,
            };
            if tx.send(cmd).is_err() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brain_toml_for_ovh_names_the_server_and_key_variable_but_holds_no_key() {
        let mut s = Settings::default();
        let (_, provider, base, key_env, stt) = PRESETS[1];
        s.provider = provider.into();
        s.base_url = base.map(str::to_string);
        s.key_env = key_env.into();
        s.stt = stt.into();
        let t = s.brain_toml();
        assert!(
            t.contains("provider = \"openai-compatible:DeepSeek-V4.1-Flash-1017\""),
            "{t}"
        );
        assert!(
            t.contains("openai-compatible = \"https://oai.endpoints.kepler.ai.cloud.ovh.net/v1\""),
            "{t}"
        );
        assert!(
            t.contains("openai-compatible = \"OVH_AI_ENDPOINTS_ACCESS_TOKEN\""),
            "{t}"
        );
        assert!(t.contains("stt = \"openai-compatible:whisper-large-v3-turbo\""), "{t}");
        s.provider = "x\"y".into();
        assert!(s.brain_toml().contains("provider = \"x\\\"y\""));
    }

    #[test]
    fn chatgpt_plan_preset_plans_through_codex_and_hears_through_ovh() {
        let mut s = Settings::default();
        let (_, provider, base, key_env, stt) = PRESETS[0];
        s.provider = provider.into();
        s.base_url = base.map(str::to_string);
        s.key_env = key_env.into();
        s.stt = stt.into();
        let t = s.brain_toml();
        assert!(t.contains("provider = \"chatgpt:gpt-6.1-terra\""), "{t}");
        assert!(t.contains("codex_effort = \"low\""), "{t}");
        assert!(!t.contains("reasoning_effort"), "{t}");
        assert!(
            t.contains("openai-compatible = \"https://oai.endpoints.kepler.ai.cloud.ovh.net/v1\""),
            "{t}"
        );
        assert!(
            t.contains("openai-compatible = \"OVH_AI_ENDPOINTS_ACCESS_TOKEN\""),
            "{t}"
        );
    }

    #[test]
    fn arguments_override_settings_and_background_needs_an_app() {
        let mut s = Settings::default();
        let a = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        apply_args(&mut s, &a(&["--mode", "drive", "--no-speak"])).unwrap();
        assert_eq!((s.mode, s.speak_replies), (Mode::Drive, false));
        assert!(apply_args(&mut s, &a(&["--mode", "background"])).is_err());
        assert!(apply_args(&mut s, &a(&["--bogus"])).is_err());
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"mode\":\"drive\""), "{json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }
}
