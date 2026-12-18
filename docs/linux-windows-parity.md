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

## Order of work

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
