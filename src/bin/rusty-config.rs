//! `rusty-config`: interactive settings for Rusty, a TUI that edits the config file in place.

mod rusty_config;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(rusty_config::run(&args));
}
