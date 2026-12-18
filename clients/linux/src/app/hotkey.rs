//! Push to talk on X11: grab Ctrl+Space (talk, held) and Ctrl+Shift+Space
//! (Live on/off) on the root window, with and without Num Lock and Caps
//! Lock. Key repeat is folded away: a release followed at once by a press of
//! the same key is the repeat, not a release.

use std::sync::mpsc::Sender;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt, GrabMode, KeyButMask, ModMask};

use crate::portal_dbus::ShortcutEvent;

const SPACE_KEYSYM: u32 = 0x0020;

pub fn grab_x11(tx: Sender<ShortcutEvent>) -> Result<(), String> {
    let (conn, screen) = x11rb::connect(None).map_err(|e| format!("X11: {e}"))?;
    let root = conn.setup().roots[screen].root;
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = conn
        .get_keyboard_mapping(min, max - min + 1)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    let per = map.keysyms_per_keycode as usize;
    let space = (0..=(max - min) as usize)
        .find(|i| map.keysyms[i * per..(i + 1) * per].contains(&SPACE_KEYSYM))
        .map(|i| min + i as u8)
        .ok_or("no Space key in the keyboard map")?;
    let locks = [
        ModMask::from(0u16),
        ModMask::M2,
        ModMask::LOCK,
        ModMask::M2 | ModMask::LOCK,
    ];
    for base in [ModMask::CONTROL, ModMask::CONTROL | ModMask::SHIFT] {
        for lock in locks {
            conn.grab_key(true, root, base | lock, space, GrabMode::ASYNC, GrabMode::ASYNC)
                .map_err(|e| e.to_string())?
                .check()
                .map_err(|e| format!("Ctrl+Space is taken by another program: {e}"))?;
        }
    }
    conn.flush().map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("freefall-x11-hotkey".into())
        .spawn(move || {
            let mut pending_release: Option<(String, u32)> = None;
            loop {
                let event = match pending_release {
                    Some(_) => match conn.poll_for_event() {
                        Ok(Some(e)) => Some(e),
                        Ok(None) => {
                            std::thread::sleep(std::time::Duration::from_millis(30));
                            match conn.poll_for_event() {
                                Ok(e) => e,
                                Err(_) => return,
                            }
                        }
                        Err(_) => return,
                    },
                    None => match conn.wait_for_event() {
                        Ok(e) => Some(e),
                        Err(_) => return,
                    },
                };
                match event {
                    Some(Event::KeyPress(k)) => {
                        let id = id_for(k.state);
                        if let Some((pid, t)) = pending_release.take()
                            && pid == id
                            && k.time.wrapping_sub(t) < 5
                        {
                            continue; // key repeat: still held
                        }
                        if tx
                            .send(ShortcutEvent {
                                id: id.into(),
                                pressed: true,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    Some(Event::KeyRelease(k)) => {
                        if let Some((id, _)) = pending_release.replace((id_for(k.state).into(), k.time))
                            && tx.send(ShortcutEvent { id, pressed: false }).is_err()
                        {
                            return;
                        }
                    }
                    None => {
                        if let Some((id, _)) = pending_release.take()
                            && tx.send(ShortcutEvent { id, pressed: false }).is_err()
                        {
                            return;
                        }
                    }
                    Some(_) => {}
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn id_for(state: KeyButMask) -> &'static str {
    if state.contains(KeyButMask::SHIFT) {
        super::settings::LIVE_ID
    } else {
        super::settings::TALK_ID
    }
}
