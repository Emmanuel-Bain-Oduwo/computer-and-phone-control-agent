//! The Linux desktop app: see `freefall_linux::app`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(freefall_linux::app::main(args));
}
