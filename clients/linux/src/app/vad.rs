//! Hands-free listening: find utterances in the always-on microphone, so
//! only speech (never silence or a quiet room) is sent to the brain.
//!
//! An energy detector over 40 ms chunks of PCM16 with an adaptive noise
//! floor: speech starts after 3 loud chunks in a row (120 ms) and keeps the
//! 320 ms before it, so the first syllable is not cut; it ends after 800 ms of
//! quiet, or at 30 s. Short bursts (a clatter of dishes) under 400 ms are
//! dropped. The brain then transcribes the utterance and starts a task only
//! after a wake word ("Jarvis, ...") or in the follow-up window.

use std::collections::VecDeque;

const START_CHUNKS: usize = 3;
const PRE_ROLL_CHUNKS: usize = 8;
const END_CHUNKS: usize = 20;
const MAX_CHUNKS: usize = 30 * 25;
const MIN_SPEECH_CHUNKS: usize = 10;
/// A chunk is loud when its level is this many times the noise floor...
const RATIO: f32 = 3.0;
/// ...and above this absolute level (PCM16 RMS), so a silent room never triggers.
const MIN_LEVEL: f32 = 400.0;

/// What one chunk did.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Nothing to send.
    Quiet,
    /// An utterance started: send these chunks (pre-roll and the start).
    Start(Vec<Vec<u8>>),
    /// Inside an utterance: send this chunk.
    Continue(Vec<u8>),
    /// The utterance ended: end it on the brain (send `input.audio.end`).
    End,
    /// Too short to be speech: drop what was sent (end it as noise).
    Discard,
}

pub struct Vad {
    floor: f32,
    pre: VecDeque<Vec<u8>>,
    loud_run: usize,
    quiet_run: usize,
    in_speech: bool,
    speech_chunks: usize,
    total: usize,
}

impl Default for Vad {
    fn default() -> Self {
        Vad {
            floor: MIN_LEVEL / RATIO,
            pre: VecDeque::new(),
            loud_run: 0,
            quiet_run: 0,
            in_speech: false,
            speech_chunks: 0,
            total: 0,
        }
    }
}

/// RMS level of a PCM16 little-endian chunk.
pub fn level(pcm: &[u8]) -> f32 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = pcm
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f64)
        .map(|v| v * v)
        .sum();
    (sum / n as f64).sqrt() as f32
}

impl Vad {
    pub fn in_speech(&self) -> bool {
        self.in_speech
    }

    /// Forget the current utterance (Freefall started speaking: its own voice
    /// must not become a request).
    pub fn reset(&mut self) {
        let floor = self.floor;
        *self = Vad::default();
        self.floor = floor;
    }

    pub fn push(&mut self, chunk: Vec<u8>) -> Step {
        let lvl = level(&chunk);
        let loud = lvl > (self.floor * RATIO).max(MIN_LEVEL);
        if !loud {
            // The floor follows the room: quickly down, slowly up.
            self.floor = if lvl < self.floor {
                0.8 * self.floor + 0.2 * lvl
            } else {
                0.995 * self.floor + 0.005 * lvl
            };
            self.floor = self.floor.max(30.0);
        }
        if !self.in_speech {
            self.loud_run = if loud { self.loud_run + 1 } else { 0 };
            self.pre.push_back(chunk);
            if self.pre.len() > PRE_ROLL_CHUNKS {
                self.pre.pop_front();
            }
            if self.loud_run >= START_CHUNKS {
                self.in_speech = true;
                self.quiet_run = 0;
                self.speech_chunks = self.loud_run;
                self.total = self.pre.len();
                return Step::Start(self.pre.drain(..).collect());
            }
            return Step::Quiet;
        }
        self.total += 1;
        if loud {
            self.quiet_run = 0;
            self.speech_chunks += 1;
        } else {
            self.quiet_run += 1;
        }
        if self.quiet_run >= END_CHUNKS || self.total >= MAX_CHUNKS {
            let enough = self.speech_chunks >= MIN_SPEECH_CHUNKS;
            self.reset();
            return if enough { Step::End } else { Step::Discard };
        }
        Step::Continue(chunk)
    }
}

/// Boost a quiet utterance so speech-to-text hears it: scale every chunk so
/// the loudest sample reaches about -3 dBFS, at most 8x (a mic set to 24%).
pub fn normalize(chunks: &mut [Vec<u8>]) {
    let peak = chunks
        .iter()
        .flat_map(|c| {
            c.chunks_exact(2)
                .map(|b| (i16::from_le_bytes([b[0], b[1]]) as i32).unsigned_abs())
        })
        .max()
        .unwrap_or(0);
    if peak == 0 {
        return;
    }
    let gain = (23_000.0 / peak as f32).min(8.0);
    if gain <= 1.05 {
        return;
    }
    for c in chunks.iter_mut() {
        for b in c.chunks_exact_mut(2) {
            let v = (i16::from_le_bytes([b[0], b[1]]) as f32 * gain).clamp(-32768.0, 32767.0) as i16;
            b.copy_from_slice(&v.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: i16) -> Vec<u8> {
        (0..960)
            .flat_map(|i| (if i % 2 == 0 { amp } else { -amp }).to_le_bytes())
            .collect()
    }

    #[test]
    fn speech_starts_with_its_pre_roll_and_ends_after_quiet() {
        let mut v = Vad::default();
        for _ in 0..20 {
            assert_eq!(v.push(tone(50)), Step::Quiet, "a quiet room sends nothing");
        }
        assert_eq!(v.push(tone(4000)), Step::Quiet);
        assert_eq!(v.push(tone(4000)), Step::Quiet);
        match v.push(tone(4000)) {
            Step::Start(chunks) => assert_eq!(chunks.len(), PRE_ROLL_CHUNKS),
            other => panic!("{other:?}"),
        }
        for _ in 0..15 {
            assert!(matches!(v.push(tone(4000)), Step::Continue(_)));
        }
        let mut ended = false;
        for _ in 0..END_CHUNKS {
            if v.push(tone(50)) == Step::End {
                ended = true;
            }
        }
        assert!(ended);
        assert!(!v.in_speech());
    }

    #[test]
    fn a_short_clatter_is_discarded() {
        let mut v = Vad::default();
        for _ in 0..10 {
            v.push(tone(50));
        }
        for _ in 0..4 {
            v.push(tone(6000));
        }
        let mut last = Step::Quiet;
        for _ in 0..END_CHUNKS {
            last = v.push(tone(50));
            if last != Step::Continue(tone(50)) && !matches!(last, Step::Continue(_)) {
                break;
            }
        }
        assert_eq!(last, Step::Discard);
    }

    #[test]
    fn quiet_speech_is_boosted_loud_speech_is_left_alone() {
        let mut quiet = vec![tone(1000)];
        normalize(&mut quiet);
        assert_eq!(level(&quiet[0]), 8000.0, "at most 8x");
        let mut loud = vec![tone(25_000)];
        normalize(&mut loud);
        assert_eq!(level(&loud[0]), 25_000.0);
    }

    #[test]
    fn level_is_rms() {
        assert_eq!(level(&tone(1000)), 1000.0);
        assert_eq!(level(&[]), 0.0);
    }
}
