# Linux and Windows parity with the Mac app

Branch: `feat/linux-windows-parity`. Goal: everything the Mac app does, on Linux (X11 and Wayland) and Windows.

The Linux and Windows clients (`clients/linux`, `clients/windows`, shared `clients/core`) are one-shot
command-line programs today: one `--text` request per run, no tray, no microphone, no voice, no overlay.
The brain (`src/freefall`) is shared and already supports everything below; the gaps are all on the client side.

## Gap matrix

| # | Feature | Mac | Linux | Windows | Where |
|---|---|---|---|---|---|
| 1 | Drive mode (real mouse/keyboard, whole screen) | Settings consent + owner proof | backends exist (XTest, portal RemoteDesktop); refused in `runner.rs` | backend exists (SendInput); refused | `core/src/runner.rs`, `core/src/consent.rs` |
| 2 | `open` apps / folders / URLs | `OpenTarget` + NSWorkspace | "cannot open apps or folders yet" | same | `core/src/session.rs::open`, new `Opener` backend |
| 3 | Spoken replies, stop speaking | AVSpeechSynthesizer / OpenAI voice | printed only | printed only | `core/src/session.rs` (Say) |
| 4 | Confirmation prompt (sends, deletes, payments) | countdown pill | auto-denied | auto-denied | `ConfirmPolicy` in `core/src/session.rs` |
| 5 | Memory, history replay, tasks | `memory.set`, `~/.freefall/memory.json` | none | none | `core/src/session.rs` |
| 6 | Persistent session (many requests) | yes | one request per run | same | `core/src/runner.rs` |
| 7 | Push to talk (mic, global hotkey) | AVAudioEngine, PCM16 24 kHz, media kind 2 | none | none | core + PipeWire / WASAPI |
| 8 | Live mode | `live.start` / `live.stop`, voice out | none | none | protocol + core + audio out |
| 9 | Companion overlay, bubble, ink drawing | SwiftUI overlay | none | none | new overlay per OS |
| 10 | Tray app, onboarding, settings, key storage | menu-bar app, Keychain | terminal only | Start-menu `.cmd` | new tray GUI; libsecret / Credential Manager |
| 11 | Esc twice, takeover | CGEvent tap | X11 yes; Wayland stop shortcut only | yes | — |
| 12 | Background mode (one app, accessibility) | AX | AT-SPI, `--private` | UIA | — (done) |

## Status (branch `feat/linux-windows-parity`)

| # | Feature | Linux | Windows |
|---|---|---|---|
| 1 | Drive mode | done, behind a typed one-time consent | still refused (input fixes not run on real Windows) |
| 2 | `open` apps / folders / links | done (`.desktop` + gio/gtk-launch/kioclient, xdg-open) | written (Start menu `.lnk`, ShellExecuteW), compile-checked only |
| 3 | Spoken replies | done (speech-dispatcher) | written (SAPI), compile-checked only |
| 4 | Confirmations | done (terminal; overlay shows the pill) | done (terminal) |
| 5 | Memory, tasks, replay | done (same `~/.freefall/memory.json` as the Mac) | core done; no Windows app yet |
| 6 | One session, many requests | done (`freefall-app`) | core done; no Windows app yet |
| 7 | Push to talk | done: hold Ctrl+Space (portal on Wayland, grab on X11), pw-record | not started |
| 8 | Live mode + agent voice | done: Ctrl+Shift+Space or tray, pw-play | not started |
| 9 | Overlay | done: X11/XWayland click-through window (state, bubble, heard, confirm, target, ink) | not started |
| 10 | Tray, setup, key storage | done: StatusNotifierItem tray, `freefall-app setup`, Secret Service keyring | not started |
| 11 | Esc twice, takeover | X11 yes; Wayland stop shortcut | yes |
| 12 | Background mode | done (AT-SPI) | done (UIA) |

Not done yet: a graphical settings window (setup runs in a terminal), Guide mode's full drawing
grammar (`draw` capability: pen, marker, cards), the Windows desktop app (tray, overlay, mic),
and Drive on Windows.

## Run the Linux app

    sudo apt install libpipewire-0.3-dev clang          # once: Wayland screen capture
    cd clients && cargo build --release -p freefall-linux --features pipewire
    ./target/release/freefall-app setup                  # model, key (to your keyring), mode, voice
    ./target/release/freefall-app                        # hold Ctrl+Space to talk

The app starts the brain itself (with `FREEFALL_PYTHON` pointing at a Python that has Freefall installed,
or a `.venv` above the binary) using `~/.freefall/brain.toml`, never `~/.config/freefall/config.toml`.
`cargo run -p freefall-linux --example overlay_demo` shows the overlay and tray for a few seconds.

## Original order of work

Phase 1, Linux first (this laptop is KDE Plasma on Wayland), Windows mirrored where the code is shared:

1. Drive mode behind its own one-time consent (`drive` typed in the terminal, kept in `client-consent.json`).
   Windows stays refused until the drive fixes listed in `runner.rs` run on a real Windows desktop.
2. `open` for apps, folders and links (`xdg-open` / `.desktop` lookup on Linux, `ShellExecuteW` on Windows).
3. Spoken replies (speech-dispatcher on Linux, SAPI on Windows), stopped by Esc.
4. Interactive confirmation in the terminal instead of always denying.
5. Persistent session: a REPL that keeps one session for many requests, plus `memory.set` from the Mac's store.

Phase 2: push to talk and Live mode (mic capture, global hotkey, voice out).
Phase 3: overlay (companion cursor, bubble, confirm pill, ink).
Phase 4: tray app, onboarding, settings, secret storage, updates.

## Build on Linux

    sudo apt install libpipewire-0.3-dev clang          # Wayland capture
    cd clients && cargo build --release -p freefall-linux --features pipewire

## Known environment-only test failures

`tests/test_accounts.py` probes the `codex` / `claude` CLIs on the machine and fails where they are signed in
differently; it is unrelated to this branch.
