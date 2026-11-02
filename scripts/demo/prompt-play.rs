// Demo-only helper (not part of rusty-prompt): switches the console output code page to UTF-8, runs a
// program that inherits the console handles, then keeps the window open.
//
// Why: under Wine 9 the conhost decodes what a child writes with the console code page (CP 437) and
// `chcp 65001` is not implemented, so UTF-8 text such as the prompt glyphs would turn into mojibake.
// On real Windows the Rust standard library writes console output as UTF-16 and none of this is needed.
//
// Usage: prompt-play.exe <hold_seconds> <program> [args...]   (built by scripts/demo/prompt-shots.sh)
use std::process::Command;

#[link(name = "kernel32")]
extern "system" {
    fn SetConsoleOutputCP(cp: u32) -> i32;
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let hold: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    // SAFETY: plain Win32 call with a constant argument; throwaway demo tool.
    unsafe {
        SetConsoleOutputCP(65001);
    }
    if let Some(program) = args.get(2) {
        let _ = Command::new(program).args(&args[3..]).status();
    }
    std::thread::sleep(std::time::Duration::from_secs(hold));
}
