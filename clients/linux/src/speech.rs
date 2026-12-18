//! Spoken replies on Linux through speech-dispatcher (`spd-say`), the
//! desktop's own speech service, so the user's chosen voice and rate apply.
//! Off with `FREEFALL_SPEAK=0`; without `spd-say` replies are only printed.
//!
//! Each reply cancels the one still playing (`spd-say -C`), as the Mac app's
//! speech does, and Esc twice cancels it at once. The text is passed as one
//! argument, never through a shell.

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use freefall_client_core::backend::{Silent, Speaker};

/// The speaker for this run: speech-dispatcher when present and not turned off.
pub fn speaker() -> Box<dyn Speaker> {
    let off = std::env::var("FREEFALL_SPEAK").is_ok_and(|v| matches!(v.trim(), "0" | "false" | "off" | "no"));
    if off || !has_spd_say() {
        return Box::new(Silent);
    }
    Box::new(SpeechDispatcher::default())
}

fn has_spd_say() -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join("spd-say").is_file()))
}

/// `playing` counts replies still being spoken: `spd-say -w` lives until its
/// speech ends (or a later -C cancels it), so hands-free listening can pause.
#[derive(Default)]
pub struct SpeechDispatcher {
    playing: Arc<AtomicUsize>,
}

impl Speaker for SpeechDispatcher {
    fn say(&mut self, text: &str) {
        let text = spoken(text);
        if text.is_empty() {
            return;
        }
        // -C first: a new reply replaces the old one instead of queueing.
        run(&["-C"], None);
        run(&["-w", "--", &text], Some(self.playing.clone()));
    }

    fn stop(&mut self) {
        run(&["-C"], None);
    }

    fn speaking(&self) -> bool {
        self.playing.load(Ordering::SeqCst) > 0
    }
}

fn run(args: &[&str], playing: Option<Arc<AtomicUsize>>) {
    if let Ok(mut child) = Command::new("spd-say")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(p) = &playing {
            p.fetch_add(1, Ordering::SeqCst);
        }
        std::thread::spawn(move || {
            let _ = child.wait();
            if let Some(p) = playing {
                p.fetch_sub(1, Ordering::SeqCst);
            }
        });
    }
}

/// What is read aloud: the reply without escapes and markup characters,
/// capped so a runaway reply does not talk for minutes.
pub fn spoken(text: &str) -> String {
    let flat: String = text
        .replace("\\n", " ")
        .chars()
        .map(|c| {
            if c.is_control() || "*_`#|<>".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let words: Vec<&str> = flat.split_whitespace().collect();
    let mut out = words.join(" ");
    if out.chars().count() > 600 {
        out = out.chars().take(600).collect::<String>() + "…";
    }
    out
}

#[cfg(test)]
mod tests {
    use super::spoken;

    #[test]
    fn replies_are_flattened_and_capped() {
        assert_eq!(spoken("**Done.**\\nOpened `Firefox`"), "Done. Opened Firefox");
        assert_eq!(spoken("  \n "), "");
        assert!(spoken(&"word ".repeat(400)).chars().count() <= 601);
    }
}
