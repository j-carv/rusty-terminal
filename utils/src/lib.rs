//! Rusty Unix utilities: native multi-call implementations of everyday Unix commands.
//!
//! One binary, many names: `ls.exe` (a hard link or copy of `rusty-utils.exe`) runs `ls`, and
//! `rusty-utils ls ...` does the same. All the `unsafe` lives in `sys`.

#![deny(unsafe_code)]

pub mod applets;
pub mod args;
pub mod cmds;
pub mod collate;
pub mod color;
pub mod ctx;
pub mod fsx;
pub mod glob;
pub mod help;
pub mod opts;
pub mod proc;
pub mod regex;
#[allow(unsafe_code)]
pub mod sys;
pub mod time;

use ctx::Ctx;

/// Runs the process: picks the applet from `argv[0]` (or the first argument for the
/// `rusty-utils` name itself) and returns the exit status.
pub fn main_entry() -> i32 {
    sys::init();
    let mut raw = args::os_args();
    let prog = raw.remove(0).text;
    let stem = stem_of(&prog);
    if let Some(applet) = applets::find(&stem) {
        return run_applet(applet, raw);
    }
    // Called by its own name: `rusty-utils <command> [args]`.
    match raw.first().map(|a| a.text.clone()) {
        Some(cmd) => match applets::find(&cmd) {
            Some(applet) => {
                raw.remove(0);
                run_applet(applet, raw)
            }
            None => meta(&cmd),
        },
        None => meta("--help"),
    }
}

/// File stem of `argv[0]`, lower case, accepting `/` and `\`: `C:\bin\LS.EXE` -> `ls`.
pub fn stem_of(prog: &str) -> String {
    let base = prog.rsplit(['/', '\\']).next().unwrap_or(prog);
    let lower = base.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

fn run_applet(applet: &applets::Applet, raw: Vec<args::RawArg>) -> i32 {
    let mut ctx = Ctx::new(applet.name);
    install_panic_hook(applet.name);
    // `--help` and `--version` come first, before the command sees any option (see `help`).
    let code = match help::answer(applet.name, &raw) {
        Some(text) => {
            ctx.out.s(&text);
            0
        }
        None => {
            let args = args::finish(raw, applet.glob, applet.spec, cfg!(windows));
            (applet.run)(&mut ctx, args)
        }
    };
    ctx.out.sync();
    sys::restore_console();
    code
}

fn install_panic_hook(name: &'static str) {
    std::panic::set_hook(Box::new(move |info| {
        let msg = info.to_string();
        if msg.contains("Broken pipe") {
            std::process::exit(if cfg!(unix) { 141 } else { 1 });
        }
        eprintln!("{name}: internal error: {msg}");
    }));
}

/// `--list`, `--help`, `--version` and unknown commands of the multi-call name.
fn meta(arg: &str) -> i32 {
    match arg {
        "--list" => {
            for a in applets::APPLETS {
                println!("{}", a.name);
            }
            0
        }
        "--version" | "-V" => {
            println!("rusty-utils {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "--help" | "-h" => {
            println!("usage: rusty-utils COMMAND [ARGS]... | --list | --version");
            0
        }
        other => {
            eprintln!("rusty-utils: unknown command '{other}'");
            127
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_stem() {
        assert_eq!(stem_of(r"C:\Users\me\bin\LS.EXE"), "ls");
        assert_eq!(stem_of("/usr/bin/cat"), "cat");
        assert_eq!(stem_of("rusty-utils"), "rusty-utils");
    }
}
