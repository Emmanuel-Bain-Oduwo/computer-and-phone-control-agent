//! Run a command with the keys saved in the keyring in its environment
//! (never printed): `cargo run --example with_key -- python bench.py`.
use freefall_linux::app::{
    secrets::Keyring,
    settings::{KEY_VARIABLES, Settings},
};

fn main() {
    let s = Settings::load();
    let mut args = std::env::args().skip(1);
    let program = args.next().expect("a command");
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    if let Ok(k) = Keyring::connect() {
        for env in KEY_VARIABLES.iter().copied().chain(std::iter::once(s.key_env.as_str())) {
            if let Ok(Some(key)) = k.get(env) {
                cmd.env(env, key);
            }
        }
    }
    std::process::exit(cmd.status().map(|st| st.code().unwrap_or(1)).unwrap_or(1));
}
