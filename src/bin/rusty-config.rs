//! `rusty-config`: interactive settings for Rusty, a TUI that edits the config file in place.

mod rusty_config;
// The host API of `ui::host` is for `rusty_ui.dll`; the executable does not call it.
#[allow(dead_code)]
#[path = "../ui/mod.rs"]
mod ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(rusty_config::run(&args));
}
