//! Microphone and voice for the Linux app, as the Mac app's `MicStreamer`
//! and `VoicePlayer`: PCM16 little-endian, 24 kHz, mono, in 40 ms chunks
//! (1920 bytes), which is what the brain takes (media kind 2) and sends
//! (kind 3).
//!
//! Capture and playback go through PipeWire's own tools (`pw-record`,
//! `pw-play`), with PulseAudio's and ALSA's as fallbacks, so the app needs no
//! audio library at build time and the desktop's chosen devices apply. The
//! microphone is open only while push to talk is held or Live mode is on.

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Sender;

pub const RATE: u32 = 24_000;
/// 40 ms of PCM16 mono at 24 kHz.
pub const CHUNK_BYTES: usize = (RATE as usize / 25) * 2;

/// The recorders tried in order: (program, arguments), raw PCM16 on stdout.
fn recorders() -> Vec<(&'static str, Vec<String>)> {
    let rate = RATE.to_string();
    vec![
        (
            "pw-record",
            vec![
                "--raw".into(),
                "--rate".into(),
                rate.clone(),
                "--channels".into(),
                "1".into(),
                "--format".into(),
                "s16".into(),
                "-".into(),
            ],
        ),
        (
            "parecord",
            vec![
                "--raw".into(),
                format!("--rate={rate}"),
                "--channels=1".into(),
                "--format=s16le".into(),
            ],
        ),
        (
            "arecord",
            vec![
                "-q".into(),
                "-t".into(),
                "raw".into(),
                "-f".into(),
                "S16_LE".into(),
                "-r".into(),
                rate,
                "-c".into(),
                "1".into(),
            ],
        ),
    ]
}

fn players() -> Vec<(&'static str, Vec<String>)> {
    let rate = RATE.to_string();
    vec![
        (
            "pw-play",
            vec![
                // Raw PCM on stdin: without --raw pw-play expects a sound
                // file, rejects "-" and exits, and nothing is heard.
                "--raw".into(),
                "--rate".into(),
                rate.clone(),
                "--channels".into(),
                "1".into(),
                "--format".into(),
                "s16".into(),
                "-".into(),
            ],
        ),
        (
            "pacat",
            vec![
                "--raw".into(),
                "--playback".into(),
                format!("--rate={rate}"),
                "--channels=1".into(),
                "--format=s16le".into(),
            ],
        ),
        (
            "aplay",
            vec![
                "-q".into(),
                "-t".into(),
                "raw".into(),
                "-f".into(),
                "S16_LE".into(),
                "-r".into(),
                rate,
                "-c".into(),
                "1".into(),
            ],
        ),
    ]
}

/// The microphone while it is open. Dropping it closes the microphone.
pub struct Mic {
    child: Child,
}

impl Mic {
    /// Open the default microphone; every 40 ms chunk goes to `send`.
    /// `send` returning false stops the reader.
    pub fn open(send: impl Fn(Vec<u8>) -> bool + Send + 'static) -> Result<Mic, String> {
        let mut last = String::from("no recorder found (install pipewire-bin, pulseaudio-utils or alsa-utils)");
        for (program, args) in recorders() {
            match Command::new(program)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(mut child) => {
                    let mut out = child.stdout.take().ok_or("no recorder output")?;
                    std::thread::Builder::new()
                        .name("freefall-mic".into())
                        .spawn(move || {
                            let mut chunk = vec![0u8; CHUNK_BYTES];
                            while out.read_exact(&mut chunk).is_ok() {
                                if !send(chunk.clone()) {
                                    return;
                                }
                            }
                        })
                        .map_err(|err| format!("microphone thread: {err}"))?;
                    return Ok(Mic { child });
                }
                Err(err) => last = format!("{program}: {err}"),
            }
        }
        Err(last)
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The agent's voice in Live mode: PCM goes to a player process; a flush
/// (the user talked over it, Live stopped) kills it so nothing queued plays.
#[derive(Default)]
pub struct VoicePlayer {
    child: Option<(Child, ChildStdin)>,
    /// When the audio written so far ends (24 kHz PCM16 mono).
    until: Option<std::time::Instant>,
}

impl VoicePlayer {
    pub fn play(&mut self, pcm: &[u8]) {
        if self.child.is_none() {
            self.child = players().into_iter().find_map(|(program, args)| {
                let mut child = Command::new(program)
                    .args(&args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()?;
                let stdin = child.stdin.take()?;
                Some((child, stdin))
            });
        }
        let now = std::time::Instant::now();
        let start = self.until.filter(|u| *u > now).unwrap_or(now);
        self.until = Some(start + std::time::Duration::from_secs_f64(pcm.len() as f64 / 48_000.0));
        let broken = match self.child.as_mut() {
            Some((_, stdin)) => stdin.write_all(pcm).is_err(),
            None => false,
        };
        if broken {
            self.flush();
        }
    }

    /// The voice is still playing (with a short tail for the speaker's echo).
    pub fn playing(&self) -> bool {
        self.until
            .is_some_and(|u| std::time::Instant::now() < u + std::time::Duration::from_millis(400))
    }

    pub fn flush(&mut self) {
        self.until = None;
        if let Some((mut child, stdin)) = self.child.take() {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for VoicePlayer {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Forward each chunk to the session's channel as [`super::Cmd::Audio`].
pub fn to_session(tx: Sender<super::Cmd>) -> impl Fn(Vec<u8>) -> bool + Send + 'static {
    move |chunk| tx.send(super::Cmd::Audio(chunk)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_are_40_ms_of_24_khz_pcm16() {
        assert_eq!(CHUNK_BYTES, 1920);
        assert!(recorders().iter().all(|(_, a)| a.iter().any(|x| x.contains("24000"))));
    }
}
