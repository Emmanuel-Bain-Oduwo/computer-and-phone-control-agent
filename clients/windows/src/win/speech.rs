//! Spoken replies on Windows with the built-in SAPI voice (the user's voice
//! and rate from Settings > Time & language > Speech). Asynchronous: a new
//! reply purges the one playing; Esc twice purges it. Off with FREEFALL_SPEAK=0.
//!
//! Not run on a real Windows desktop yet: compile-checked only.

use freefall_client_core::backend::{Silent, Speaker};
use windows::Win32::Media::Speech::{ISpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SpVoice};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{HSTRING, PCWSTR};

pub fn speaker() -> Box<dyn Speaker> {
    let off = std::env::var("FREEFALL_SPEAK").is_ok_and(|v| matches!(v.trim(), "0" | "false" | "off" | "no"));
    if off {
        return Box::new(Silent);
    }
    // SAFETY: COM is initialized on this thread (win::real); SpVoice is an in-process server.
    match unsafe { CoCreateInstance::<_, ISpVoice>(&SpVoice, None, CLSCTX_ALL) } {
        Ok(voice) => Box::new(Sapi { voice }),
        Err(_) => Box::new(Silent),
    }
}

pub struct Sapi {
    voice: ISpVoice,
}

impl Speaker for Sapi {
    fn say(&mut self, text: &str) {
        let flat: String = text
            .replace("\\n", " ")
            .chars()
            .filter(|c| !c.is_control())
            .take(600)
            .collect();
        if flat.trim().is_empty() {
            return;
        }
        let text = HSTRING::from(flat);
        let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32;
        // SAFETY: `text` outlives the call; SAPI copies it for async speech.
        let _ = unsafe { self.voice.Speak(&text, flags, None) };
    }

    fn stop(&mut self) {
        let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32;
        // SAFETY: a null text with PURGEBEFORESPEAK stops what is playing.
        let _ = unsafe { self.voice.Speak(PCWSTR::null(), flags, None) };
    }
}
