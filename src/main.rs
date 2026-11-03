//! rterm entry point: hand-rolled argument parsing and mode dispatch.
//!
//! Release builds on Windows use the GUI subsystem so no console window
//! flashes. Headless and screenshot modes call `AttachConsole(ATTACH_PARENT_PROCESS)`
//! so their output reaches the parent console (redirected handles are left alone).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
use rterm::core::config::Config;
#[cfg(windows)]
use rterm::platform::screenshot;
#[cfg(windows)]
use rterm::platform::session::Session;
#[cfg(windows)]
use rterm::platform::shell;
#[cfg(windows)]
use rterm::platform::window::{self, Options};
#[cfg(windows)]
use std::io::Write;
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::mpsc::RecvTimeoutError;
#[cfg(windows)]
use std::time::{Duration, Instant};
#[cfg(windows)]
const POLL: Duration = Duration::from_millis(20);

/// What the process was asked to do.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Mode {
    /// Normal interactive window (default).
    Window,
    /// ConPTY + parser without a window; prints the grid snapshot.
    Headless,
    /// Render the grid off-screen and save it as a BMP.
    Screenshot(PathBuf),
    /// Open the real window, idle N milliseconds, print memory counters and close.
    MeasureRam(u64),
}

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Args {
    mode: Mode,
    config: Option<PathBuf>,
    /// `--cmd`: command line the headless PTY runs (default `cmd.exe`).
    cmd: Option<String>,
    /// `--timeout-ms`: how long headless mode waits for the child to exit.
    timeout_ms: Option<u64>,
    /// `--cwd`: directory the shell starts in (the Explorer context menu passes the folder).
    cwd: Option<PathBuf>,
    /// `--tab`: a command line for one more tab, opened in the background; repeatable.
    tabs: Vec<String>,
    /// `--size COLSxROWS`: initial window size in cells, over `[window] cols/rows`.
    size: Option<(u32, u32)>,
    /// `--split right=<cmd>` / `--split down=<cmd>`: splits the newest pane of the tab named
    /// by the last `--tab` (the first tab before any `--tab`), running another command line;
    /// repeatable. One list per tab, the first tab's first.
    splits: Vec<Vec<(bool, String)>>,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_args<I: Iterator<Item = String>>(mut it: I) -> Result<Args, String> {
    let mut mode = Mode::Window;
    let mut config = None;
    let mut cmd = None;
    let mut timeout_ms = None;
    let mut cwd = None;
    let mut tabs = Vec::new();
    let mut size = None;
    let mut splits = vec![Vec::new()];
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
            "--cmd" => cmd = Some(it.next().ok_or("--cmd needs a command line")?),
            "--cwd" => cwd = Some(PathBuf::from(it.next().ok_or("--cwd needs a directory")?)),
            "--tab" => {
                tabs.push(it.next().ok_or("--tab needs a command line")?);
                splits.push(Vec::new());
            }
            "--split" => {
                let text = it.next().ok_or("--split needs right=<cmd> or down=<cmd>")?;
                let tab = splits.last_mut().expect("one list per tab");
                tab.push(match text.split_once('=') {
                    Some(("right", cmd)) => (true, cmd.to_string()),
                    Some(("down", cmd)) => (false, cmd.to_string()),
                    _ => {
                        return Err(format!(
                            "invalid split: {text} (expected right=<cmd> or down=<cmd>)"
                        ))
                    }
                });
            }
            "--size" => {
                let text = it.next().ok_or("--size needs COLSxROWS")?;
                size = Some(parse_size(&text)?);
            }
            "--timeout-ms" => {
                let ms = it.next().ok_or("--timeout-ms needs a duration in ms")?;
                timeout_ms = Some(ms.parse().map_err(|_| format!("invalid duration: {ms}"))?);
            }
            "--measure-ram" => {
                let ms = it.next().ok_or("--measure-ram needs a duration in ms")?;
                let ms = ms.parse().map_err(|_| format!("invalid duration: {ms}"))?;
                mode = Mode::MeasureRam(ms);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Args {
        mode,
        config,
        cmd,
        timeout_ms,
        cwd,
        tabs,
        size,
        splits,
    })
}

/// `100x30` as columns and rows (10 to 1000 and 2 to 500, like `[window] cols/rows`).
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let bad = || format!("invalid size: {text} (expected COLSxROWS, e.g. 100x30)");
    let (cols, rows) = text.split_once(['x', 'X']).ok_or_else(bad)?;
    let (cols, rows): (u32, u32) = (
        cols.parse().map_err(|_| bad())?,
        rows.parse().map_err(|_| bad())?,
    );
    if (10..=1000).contains(&cols) && (2..=500).contains(&rows) {
        Ok((cols, rows))
    } else {
        Err(bad())
    }
}

#[cfg(windows)]
fn main() {
    rterm::platform::perf::init();
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("rterm: {e}");
            std::process::exit(2);
        }
    };
    let config_path = args
        .config
        .clone()
        .or_else(|| Some(rterm::core::settings::file::default_path()));
    let (config, config_text) = load_config(args.config.as_deref(), config_path.as_deref());
    rterm::platform::perf::mark("config");
    // The modes that run one fixed program use `--cmd`, else `[shell] program` as it is. The
    // window starts the shell with everything `[shell]` asks for (see `shell::launch_for`),
    // unless `--cmd` names the program; `--measure-ram` always measures an idle `cmd.exe` (the
    // numbers must not depend on which shells the machine has).
    let plain = || {
        args.cmd
            .clone()
            .unwrap_or_else(|| shell::default_command(&config.shell))
    };
    match args.mode {
        Mode::Headless => {
            rterm::sys::attach_parent_console();
            let timeout = Duration::from_millis(args.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS));
            std::process::exit(headless(&plain(), timeout));
        }
        Mode::Window => {
            crash_log(true);
            run_window(
                &config,
                launch(args.cmd.clone(), None, (config_path, config_text), &args),
            )
        }
        Mode::MeasureRam(ms) => {
            crash_log(false);
            let cmd = args.cmd.clone().unwrap_or_else(|| "cmd.exe".to_string());
            run_window(
                &config,
                launch(Some(cmd), Some(ms), (config_path, config_text), &args),
            );
        }
        Mode::Screenshot(path) => {
            rterm::sys::attach_parent_console();
            let timeout = Duration::from_millis(args.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS));
            if let Err(e) = screenshot::run(&config, &plain(), &path, timeout) {
                eprintln!("rterm: screenshot failed: {e}");
                std::process::exit(1);
            }
        }
    }
}

/// Panic hook of the window modes (see `platform::crash`); `dialog`: also show the message box.
/// `--headless`, `--screenshot` and the tests keep the default panic behavior.
#[cfg(windows)]
fn crash_log(dialog: bool) {
    rterm::platform::crash::install(dialog);
    rterm::platform::crash::arm_test_panic();
}

/// What the window runs: the shell, where, how big, and which config file it follows (the
/// default file, `rusty-config`'s, when `--config` is not given) with the text applied.
#[cfg(windows)]
fn launch(
    cmd: Option<String>,
    measure_ms: Option<u64>,
    (config_path, config_text): (Option<PathBuf>, Option<String>),
    args: &Args,
) -> Options {
    Options {
        cmd,
        tabs: args.tabs.clone(),
        measure_ms,
        config_path,
        config_text,
        cwd: args.cwd.clone(),
        size: args.size,
        splits: args.splits.clone(),
    }
}

/// Reads the config, and returns it with the text of the file when that was valid (what is
/// running, for the live reload to compare with). A file named with `--config` (`explicit`)
/// must exist and be valid, or the process exits with status 2; the default file is optional,
/// and one with errors is logged and ignored so the window still opens (fixing the file
/// reloads it).
#[cfg(windows)]
fn load_config(
    explicit: Option<&std::path::Path>,
    default: Option<&std::path::Path>,
) -> (Config, Option<String>) {
    let Some(path) = explicit.or(default) else {
        return (Config::default(), None);
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) if explicit.is_none() => return (Config::default(), None),
        Err(e) => {
            eprintln!("rterm: cannot read {}: {e}", path.display());
            std::process::exit(2);
        }
    };
    let (config, diags) = rterm::core::config::parse_report(&text);
    for d in &diags {
        eprintln!("rterm: {}: {d}", path.display());
    }
    if diags.iter().any(|d| d.is_error()) {
        if explicit.is_none() {
            return (Config::default(), None);
        }
        std::process::exit(2);
    }
    (config, Some(text))
}

#[cfg(windows)]
fn run_window(config: &Config, options: Options) {
    if let Err(e) = window::run(config, &options) {
        eprintln!("rterm: {e}");
        // A release build is the GUI subsystem: nothing shows stderr, so the user gets a box. Startup
        // fails here when the pseudo console (ConPTY, Windows 10 1809+) cannot be created.
        let text = format!(
            "O Rusty não conseguiu abrir o terminal: {e}\n\nO Rusty precisa do ConPTY (Windows 10 1809 ou mais novo, ou Windows 11)."
        );
        rterm::sys::diag::error_box(&text, "Rusty");
        std::process::exit(1);
    }
}

#[cfg(windows)]
const DEFAULT_TIMEOUT_MS: u64 = 5000;
/// Exit status of `--headless` when the timeout elapsed before the child exited (as `timeout(1)`).
#[cfg(windows)]
const EXIT_TIMEOUT: i32 = 124;
/// After the child exits, output is drained until the pipe is quiet this long.
#[cfg(windows)]
const DRAIN_QUIET: Duration = Duration::from_millis(300);

/// Columns and rows of the headless terminal.
#[cfg(windows)]
const HEADLESS_SIZE: (u16, u16) = (80, 25);

/// Runs `cmd` on a PTY, feeds its output to the VT terminal (answering the queries the child
/// or conhost send) and prints the final grid snapshot to stdout once the child has exited
/// and its output went quiet, or after `timeout`. Returns the process exit status: 0 if the
/// child exited, 124 on timeout (the snapshot is still printed), 1 if the PTY could not be
/// started or written to.
#[cfg(windows)]
fn headless(cmd: &str, timeout: Duration) -> i32 {
    let (cols, rows) = HEADLESS_SIZE;
    let mut session = match Session::spawn(cmd, cols, rows, None) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("rterm: cannot start {cmd:?}: {e}");
            return 1;
        }
    };
    let deadline = Instant::now() + timeout;
    let mut exited = false;
    let mut quiet_until = None;
    let status = loop {
        let wait = quiet_until.unwrap_or(deadline);
        let step = wait.saturating_duration_since(Instant::now()).min(POLL);
        match session.pty.output().recv_timeout(step) {
            Ok(chunk) => {
                if let Err(e) = session.feed(&chunk) {
                    eprintln!("rterm: cannot write to the child: {e}");
                    break 1;
                }
                if exited {
                    quiet_until = Some(Instant::now() + DRAIN_QUIET);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break 0,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !exited && session.pty.wait_exit(Duration::ZERO) {
            exited = true;
            quiet_until = Some(Instant::now() + DRAIN_QUIET);
        }
        if exited && Instant::now() >= quiet_until.unwrap_or(deadline) {
            break 0;
        }
        if !exited && Instant::now() >= deadline {
            break EXIT_TIMEOUT;
        }
    };
    let snapshot = session.term.grid.snapshot();
    let _ = std::io::stdout().write_all(snapshot.as_bytes());
    status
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
        assert_eq!(a.cmd, None);
        assert_eq!(a.timeout_ms, None);
        assert_eq!(a.cwd, None);
        assert_eq!(a.size, None);
    }

    #[test]
    fn splits_belong_to_the_last_tab_named() {
        let a = parse(&[
            "--split",
            "right=a b",
            "--tab",
            "t1",
            "--split",
            "down=c=d",
            "--split",
            "right=e",
            "--tab",
            "t2",
        ])
        .unwrap();
        assert_eq!(a.tabs, ["t1", "t2"]);
        assert_eq!(
            a.splits,
            [
                vec![(true, "a b".to_string())],
                vec![(false, "c=d".to_string()), (true, "e".to_string())],
                vec![]
            ]
        );
        assert!(parse(&["--split", "left=x"]).is_err());
        assert!(parse(&["--split", "right"]).is_err());
        assert_eq!(parse(&[]).unwrap().splits, [Vec::<(bool, String)>::new()]);
    }

    #[test]
    fn parses_cwd_and_size() {
        let a = parse(&["--cwd", r"C:\Users\dev\my project", "--size", "100x30"]).unwrap();
        assert_eq!(a.cwd, Some(PathBuf::from(r"C:\Users\dev\my project")));
        assert_eq!(a.size, Some((100, 30)));
        assert_eq!(parse_size("10X2"), Ok((10, 2)));
        for bad in [
            "100", "100x", "x30", "9x30", "100x1", "1001x30", "100x501", "axb",
        ] {
            assert!(parse_size(bad).is_err(), "{bad}");
        }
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
        let a = parse(&["--headless", "--cmd", "cmd /c dir", "--timeout-ms", "250"]).unwrap();
        assert_eq!(a.mode, Mode::Headless);
        assert_eq!(a.cmd.as_deref(), Some("cmd /c dir"));
        assert_eq!(a.timeout_ms, Some(250));
        let a = parse(&["--config", "c.conf", "--headless"]).unwrap();
        assert_eq!(a.config, Some("c.conf".into()));
        assert_eq!(a.mode, Mode::Headless);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["--screenshot"]).is_err());
        assert!(parse(&["--measure-ram", "abc"]).is_err());
        assert!(parse(&["--cmd"]).is_err());
        assert!(parse(&["--timeout-ms", "x"]).is_err());
        assert!(parse(&["--cwd"]).is_err());
        assert!(parse(&["--size", "wide"]).is_err());
    }
}
