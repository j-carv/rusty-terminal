//! rterm entry point: hand-rolled argument parsing and mode dispatch.
//!
//! Release builds on Windows use the GUI subsystem so no console window
//! flashes. Headless and screenshot modes will call
//! `AttachConsole(ATTACH_PARENT_PROCESS)` to print to the parent console (M1).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

/// What the process was asked to do.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Mode {
    /// Normal interactive window (default).
    Window,
    /// ConPTY + parser without a window; dumps the grid as text.
    Headless,
    /// Render the grid off-screen and save it as a BMP.
    Screenshot(PathBuf),
    /// Idle for N milliseconds, then print memory counters.
    MeasureRam(u64),
}

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Args {
    mode: Mode,
    config: Option<PathBuf>,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_args<I: Iterator<Item = String>>(mut it: I) -> Result<Args, String> {
    let mut mode = Mode::Window;
    let mut config = None;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--headless" => mode = Mode::Headless,
            "--screenshot" => {
                let path = it.next().ok_or("--screenshot needs an output path")?;
                mode = Mode::Screenshot(PathBuf::from(path));
            }
            "--config" => {
                let path = it.next().ok_or("--config needs a path")?;
                config = Some(PathBuf::from(path));
            }
            "--measure-ram" => {
                let ms = it.next().ok_or("--measure-ram needs a duration in ms")?;
                let ms = ms.parse().map_err(|_| format!("invalid duration: {ms}"))?;
                mode = Mode::MeasureRam(ms);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Args { mode, config })
}

#[cfg(windows)]
fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("rterm: {e}");
            std::process::exit(2);
        }
    };
    match args.mode {
        Mode::MeasureRam(ms) => measure_ram(ms),
        mode => {
            let config = args.config.as_deref();
            eprintln!("rterm: {mode:?} (config: {config:?}) not yet implemented");
        }
    }
}

/// Sleeps `ms` to let startup settle, then prints one parseable line.
#[cfg(windows)]
fn measure_ram(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
    match rterm::sys::memory_usage() {
        Some(m) => println!(
            "working_set_kb={} private_kb={}",
            m.working_set / 1024,
            m.private / 1024
        ),
        None => {
            eprintln!("rterm: GetProcessMemoryInfo failed");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    println!("rterm only runs on Windows (cross-compile with --target x86_64-pc-windows-gnu).");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults_to_window() {
        let a = parse(&[]).unwrap();
        assert_eq!(a.mode, Mode::Window);
        assert_eq!(a.config, None);
    }

    #[test]
    fn parses_modes_and_config() {
        assert_eq!(parse(&["--headless"]).unwrap().mode, Mode::Headless);
        assert_eq!(
            parse(&["--screenshot", "a.bmp"]).unwrap().mode,
            Mode::Screenshot("a.bmp".into())
        );
        assert_eq!(
            parse(&["--measure-ram", "2000"]).unwrap().mode,
            Mode::MeasureRam(2000)
        );
        let a = parse(&["--config", "c.conf", "--headless"]).unwrap();
        assert_eq!(a.config, Some("c.conf".into()));
        assert_eq!(a.mode, Mode::Headless);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["--screenshot"]).is_err());
        assert!(parse(&["--measure-ram", "abc"]).is_err());
    }
}
