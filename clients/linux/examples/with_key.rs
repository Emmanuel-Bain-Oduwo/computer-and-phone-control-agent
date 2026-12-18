//! Run a command with the planner's key from the keyring in its environment
//! (never printed): `cargo run --example with_key -- python bench.py`.
use freefall_linux::app::{secrets::Keyring, settings::Settings};

fn main() {
    let s = Settings::load();
    let mut args = std::env::args().skip(1);
    let program = args.next().expect("a command");
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    if let Ok(Some(key)) = Keyring::connect().and_then(|k| k.get(&s.key_env)) {
        cmd.env(&s.key_env, key);
    }
    std::process::exit(cmd.status().map(|st| st.code().unwrap_or(1)).unwrap_or(1));
}
