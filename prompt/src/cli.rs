//! Command line: `print`, `themes`, `preview`, `z`, `status`, `version`, `help` (and `init`).

use crate::ansi::{ColorMode, Shell};
use crate::config::{self, Settings};
use crate::facts::{self, Request};
use crate::git::{self, hex, HeadInfo, Options, Repo};
use crate::preview;
use crate::render::{render, render_transient, RenderOpts};
use crate::sys::{self, TimeOfDay};
use crate::theme::Theme;
use crate::z;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const USAGE: &str = "\
rusty-prompt: fast prompt for the Rusty terminal

usage:
  rusty-prompt print [--theme NAME|FILE] [--status N] [--duration-ms N] [--jobs N]
                     [--shell pwsh|powershell|bash|zsh|plain] [--cwd DIR] [--width N]
                     [--time HH:MM[:SS]] [--first] [--transient] [--no-git]
                     [--color truecolor|256|none] [--zadd]
  rusty-prompt themes
  rusty-prompt preview [--theme NAME|FILE | --all] [--width N] [--color truecolor|256|none]
  rusty-prompt init pwsh|powershell [--unix]
  rusty-prompt z add DIR | query FRAGMENT... | list | remove DIR
  rusty-prompt status [DIR] [--no-files] [--no-untracked] [--threads N]
  rusty-prompt version
";

/// What the command asks the process to do.
pub struct Outcome {
    /// Text for stdout.
    pub stdout: String,
    /// Text for stderr.
    pub stderr: String,
    /// Process exit code.
    pub code: i32,
}

impl Outcome {
    fn ok(stdout: String) -> Outcome {
        Outcome {
            stdout,
            stderr: String::new(),
            code: 0,
        }
    }

    fn fail(code: i32, stderr: impl Into<String>) -> Outcome {
        Outcome {
            stdout: String::new(),
            stderr: stderr.into(),
            code,
        }
    }
}

/// Runs the command line (`args` without the program name) and returns what to print.
pub fn run(args: &[String]) -> Outcome {
    let rest = args.get(1..).unwrap_or(&[]);
    match args.first().map(String::as_str) {
        Some("print") => print(rest),
        Some("themes") => themes(),
        Some("preview") => preview_cmd(rest),
        Some("init") => init(rest),
        Some("z") => z_cmd(rest),
        Some("status") => status_cmd(rest),
        Some("version" | "--version" | "-V") => {
            Outcome::ok(format!("rusty-prompt {}\n", env!("CARGO_PKG_VERSION")))
        }
        Some("help" | "--help" | "-h") => Outcome::ok(USAGE.to_string()),
        Some(other) => Outcome::fail(
            2,
            format!("rusty-prompt: unknown command `{other}`\n\n{USAGE}"),
        ),
        None => Outcome::fail(2, USAGE),
    }
}

/// Splits `--flag=value` into its parts.
fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((f, v)) if f.starts_with("--") => (f, Some(v)),
        _ => (arg, None),
    }
}

/// Parses `HH:MM` or `HH:MM:SS`.
fn parse_time(s: &str) -> Option<TimeOfDay> {
    let mut it = s.split(':').map(|p| p.parse::<u8>().ok());
    let hour = it.next()??;
    let minute = it.next()??;
    let second = it.next().unwrap_or(Some(0))?;
    (hour < 24 && minute < 60 && second < 60 && it.next().is_none()).then_some(TimeOfDay {
        hour,
        minute,
        second,
    })
}

#[derive(Debug, Default)]
struct PrintArgs {
    theme: Option<String>,
    status: i32,
    duration_ms: Option<u64>,
    jobs: u32,
    shell: Option<Shell>,
    cwd: Option<String>,
    width: Option<usize>,
    time: Option<TimeOfDay>,
    first: bool,
    transient: bool,
    no_git: bool,
    color: Option<ColorMode>,
    zadd: bool,
}

fn parse_print(args: &[String]) -> Result<PrintArgs, String> {
    let mut p = PrintArgs::default();
    let mut it = args.iter();
    while let Some(raw) = it.next() {
        let (flag, inline) = split_flag(raw);
        let mut value = |name: &str| -> Result<String, String> {
            inline
                .map(str::to_string)
                .or_else(|| it.next().cloned())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        let bad = |name: &str, v: &str| format!("invalid value `{v}` for {name}");
        match flag {
            "--theme" => p.theme = Some(value(flag)?),
            "--status" => {
                let v = value(flag)?;
                p.status = v.parse().map_err(|_| bad(flag, &v))?;
            }
            "--duration-ms" => {
                let v = value(flag)?;
                p.duration_ms = Some(v.parse().map_err(|_| bad(flag, &v))?);
            }
            "--jobs" => {
                let v = value(flag)?;
                p.jobs = v.parse().map_err(|_| bad(flag, &v))?;
            }
            "--shell" => {
                let v = value(flag)?;
                p.shell = Some(Shell::parse(&v).ok_or_else(|| bad(flag, &v))?);
            }
            "--cwd" => p.cwd = Some(value(flag)?),
            "--width" => {
                let v = value(flag)?;
                p.width = Some(v.parse().map_err(|_| bad(flag, &v))?);
            }
            "--time" => {
                let v = value(flag)?;
                p.time = Some(parse_time(&v).ok_or_else(|| bad(flag, &v))?);
            }
            "--color" => {
                let v = value(flag)?;
                p.color = Some(ColorMode::parse(&v).ok_or_else(|| bad(flag, &v))?);
            }
            "--first" => p.first = true,
            "--transient" => p.transient = true,
            "--no-git" => p.no_git = true,
            "--zadd" => p.zadd = true,
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    Ok(p)
}

/// Theme from the flag, the settings or the default; a broken theme falls back to the default and warns.
fn pick_theme(flag: Option<&str>, settings: &Settings, warnings: &mut Vec<String>) -> Theme {
    let spec = flag.or(settings.theme.as_deref());
    match spec {
        None => config::default_theme(&settings.overrides),
        Some(spec) => config::resolve_theme(spec, &settings.overrides).unwrap_or_else(|e| {
            warnings.push(format!("rusty-prompt: {e}; using the default theme"));
            config::default_theme(&settings.overrides)
        }),
    }
}

fn print(args: &[String]) -> Outcome {
    let p = match parse_print(args) {
        Ok(p) => p,
        Err(e) => return Outcome::fail(2, format!("rusty-prompt print: {e}\n")),
    };
    let (settings, mut warnings) = config::load_settings();
    let theme = pick_theme(p.theme.as_deref(), &settings, &mut warnings);
    let color = p.color.or(settings.color).unwrap_or(ColorMode::TrueColor);
    let opts = RenderOpts {
        shell: p.shell.unwrap_or(Shell::Plain),
        color,
        first: p.first,
    };
    let mut wanted = theme.list("theme", "left");
    wanted.extend(theme.list("theme", "right"));
    let git = (settings.git && !p.no_git).then(|| Options {
        budget: Duration::from_millis(settings.git_budget_ms),
        untracked: settings.git_untracked,
        ..Options::default()
    });
    let req = Request {
        cwd: p.cwd.clone(),
        status: p.status,
        duration_ms: p.duration_ms,
        jobs: p.jobs,
        width: p.width,
        time: p.time,
        wanted,
        git,
    };
    let facts = if p.transient {
        crate::facts::Facts {
            status: p.status,
            ..Default::default()
        }
    } else {
        facts::collect(&req)
    };
    let stdout = if p.transient {
        render_transient(&theme, &facts, &opts)
    } else {
        render(&theme, &facts, &opts)
    };
    if p.zadd {
        record_visit(p.cwd.as_deref());
    }
    Outcome {
        stdout,
        stderr: warnings.iter().map(|w| format!("{w}\n")).collect(),
        code: 0,
    }
}

/// Remembers the current directory in the `z` database (skipping the home directory and roots).
fn record_visit(cwd: Option<&str>) {
    let Some(dir) = cwd
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
    else {
        return;
    };
    let text = dir.to_string_lossy().into_owned();
    let is_home = git::config::home().is_some_and(|h| h == dir);
    if is_home || dir.parent().is_none() || !dir.is_dir() {
        return;
    }
    if let Some(file) = z::db_path() {
        let mut db = z::load(&file);
        db.add(&text, z::now());
        let _ = z::save(&file, &db);
    }
}

fn themes() -> Outcome {
    let (settings, _) = config::load_settings();
    let current = settings
        .theme
        .unwrap_or_else(|| crate::theme::DEFAULT.to_string());
    let mut out = String::new();
    for (name, source, desc) in config::list_themes() {
        let mark = if name == current { '*' } else { ' ' };
        out.push_str(&format!("{mark} {name:<12} {source:<9} {desc}\n"));
    }
    Outcome::ok(out)
}

fn preview_cmd(args: &[String]) -> Outcome {
    let (mut theme, mut width, mut color, mut all) = (None, 100usize, ColorMode::TrueColor, false);
    let mut it = args.iter();
    while let Some(raw) = it.next() {
        let (flag, inline) = split_flag(raw);
        let mut value = || inline.map(str::to_string).or_else(|| it.next().cloned());
        match flag {
            "--theme" => theme = value(),
            "--all" => all = true,
            "--width" => match value().and_then(|v| v.parse().ok()) {
                Some(w) => width = w,
                None => return Outcome::fail(2, "rusty-prompt preview: --width needs a number\n"),
            },
            "--color" => match value().and_then(|v| ColorMode::parse(&v)) {
                Some(c) => color = c,
                None => {
                    return Outcome::fail(
                        2,
                        "rusty-prompt preview: --color needs truecolor, 256 or none\n",
                    )
                }
            },
            other => {
                return Outcome::fail(
                    2,
                    format!("rusty-prompt preview: unknown option `{other}`\n"),
                )
            }
        }
    }
    let (settings, mut warnings) = config::load_settings();
    let mut themes = Vec::new();
    if all {
        for (name, _, _) in config::list_themes() {
            match config::resolve_theme(&name, &settings.overrides) {
                Ok(t) => themes.push(t),
                Err(e) => return Outcome::fail(1, format!("rusty-prompt preview: {e}\n")),
            }
        }
        return Outcome::ok(preview::render_all(&themes, width, color));
    }
    let theme = pick_theme(theme.as_deref(), &settings, &mut warnings);
    Outcome::ok(preview::render_session(&theme, width, color))
}

/// The PowerShell integration script (the same file as `shell/rusty-init.ps1`).
const PWSH_INIT: &str = include_str!("../../shell/rusty-init.ps1");

/// Text that makes the script use this executable and, optionally, load the Unix commands script.
fn init_preamble(exe: Option<&std::path::Path>, unix: bool) -> String {
    let mut pre = String::new();
    if unix {
        pre.push_str("$env:RUSTY_UNIX = '1'\n");
    }
    if let Some(exe) = exe {
        pre.push_str(&format!(
            "$global:RustyPromptExe = '{}'\n",
            exe.display().to_string().replace('\'', "''")
        ));
    }
    pre
}

fn init(args: &[String]) -> Outcome {
    let unix = args.iter().any(|a| a == "--unix");
    match args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(String::as_str)
    {
        Some("pwsh" | "powershell") => {
            let exe = std::env::current_exe().ok();
            Outcome::ok(format!(
                "{}{PWSH_INIT}",
                init_preamble(exe.as_deref(), unix)
            ))
        }
        Some(shell) => Outcome::fail(
            2,
            format!("rusty-prompt init: unsupported shell `{shell}`\n"),
        ),
        None => Outcome::fail(2, "usage: rusty-prompt init pwsh|powershell [--unix]\n"),
    }
}

fn z_cmd(args: &[String]) -> Outcome {
    let Some(file) = z::db_path() else {
        return Outcome::fail(1, "rusty-prompt z: no data directory (set RUSTY_HOME)\n");
    };
    let rest = args.get(1..).unwrap_or(&[]);
    match args.first().map(String::as_str) {
        Some("add") => {
            let Some(dir) = rest.first() else {
                return Outcome::fail(2, "usage: rusty-prompt z add DIR\n");
            };
            let mut db = z::load(&file);
            db.add(dir, z::now());
            match z::save(&file, &db) {
                Ok(()) => Outcome::ok(String::new()),
                Err(e) => Outcome::fail(1, format!("rusty-prompt z: {}: {e}\n", file.display())),
            }
        }
        Some("query") => z_query(&file, rest),
        Some("list") => {
            let db = z::load(&file);
            let now = z::now();
            let mut rows: Vec<_> = db
                .entries
                .iter()
                .map(|e| (z::score(e, now), &e.path))
                .collect();
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
            Outcome::ok(
                rows.iter()
                    .map(|(s, p)| format!("{s:>9.1} {p}\n"))
                    .collect(),
            )
        }
        Some("remove") => {
            let Some(dir) = rest.first() else {
                return Outcome::fail(2, "usage: rusty-prompt z remove DIR\n");
            };
            let mut db = z::load(&file);
            if !db.remove(dir) {
                return Outcome::fail(1, String::new());
            }
            match z::save(&file, &db) {
                Ok(()) => Outcome::ok(String::new()),
                Err(e) => Outcome::fail(1, format!("rusty-prompt z: {e}\n")),
            }
        }
        _ => Outcome::fail(
            2,
            "usage: rusty-prompt z add DIR | query FRAGMENT... | list | remove DIR\n",
        ),
    }
}

/// Best existing directory for the fragments (other than the current one); exit code 1 when none.
fn z_query(file: &std::path::Path, fragments: &[String]) -> Outcome {
    let db = z::load(file);
    let cwd = std::env::current_dir().ok();
    let hit = db.query(fragments, z::now()).into_iter().find(|e| {
        PathBuf::from(&e.path).is_dir()
            && cwd
                .as_deref()
                .is_none_or(|c| c != std::path::Path::new(&e.path))
    });
    match hit {
        Some(e) => Outcome::ok(format!("{}\n", e.path)),
        None => Outcome::fail(1, String::new()),
    }
}

fn status_cmd(args: &[String]) -> Outcome {
    let mut opts = Options::default();
    let mut path = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--no-files" => opts.files = false,
            "--no-untracked" => opts.untracked = false,
            "--threads" => opts.threads = it.next().and_then(|v| v.parse().ok()).unwrap_or(1),
            _ => path = Some(a),
        }
    }
    let start = path.map_or_else(
        || std::env::current_dir().unwrap_or_default(),
        PathBuf::from,
    );
    let t0 = Instant::now();
    let Some(repo) = Repo::discover(&start) else {
        return Outcome::ok("not a git repository\n".to_string());
    };
    let st = git::status(&repo, &opts);
    let head = match &st.head {
        HeadInfo::Branch(b) => format!("branch {b}"),
        HeadInfo::Unborn(b) => format!("unborn {b}"),
        HeadInfo::Detached(o) => format!("detached {}", &hex(o)[..7]),
    };
    let n = |v: Option<u32>| v.map_or("?".to_string(), |v| v.to_string());
    let c = &st.counts;
    Outcome::ok(format!(
        "{head} upstream={:?} ahead_behind={:?} state={:?} stash={}\nstaged={} modified={} deleted={} untracked={} conflicted={}\nelapsed {:.2} ms\n",
        st.upstream,
        st.ahead_behind,
        st.state,
        st.stash,
        n(c.staged),
        n(c.modified),
        n(c.deleted),
        n(c.untracked),
        n(c.conflicted),
        t0.elapsed().as_secs_f64() * 1000.0
    ))
}

/// Entry point used by `main`: runs the command, prints, returns the exit code.
pub fn main(args: &[String]) -> i32 {
    sys::enable_ansi();
    let out = run(args);
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(out.stdout.as_bytes());
    let _ = stdout.flush();
    if !out.stderr.is_empty() {
        let _ = std::io::stderr().write_all(out.stderr.as_bytes());
    }
    out.code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn time_parsing() {
        assert_eq!(
            parse_time("14:32"),
            Some(TimeOfDay {
                hour: 14,
                minute: 32,
                second: 0
            })
        );
        assert_eq!(
            parse_time("09:05:03"),
            Some(TimeOfDay {
                hour: 9,
                minute: 5,
                second: 3
            })
        );
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("1:2:3:4"), None);
        assert_eq!(parse_time("x"), None);
    }

    #[test]
    fn print_flags_parse_in_both_spellings() {
        let p = parse_print(&args("--status 3 --duration-ms=5000 --jobs 2 --shell bash --first --transient --no-git --zadd")).unwrap();
        assert_eq!((p.status, p.duration_ms, p.jobs), (3, Some(5000), 2));
        assert_eq!(p.shell, Some(Shell::Bash));
        assert!(p.first && p.transient && p.no_git && p.zadd);
        assert_eq!(parse_print(&args("--status -1")).unwrap().status, -1);
    }

    #[test]
    fn print_flag_errors_are_specific() {
        assert!(parse_print(&args("--status x"))
            .unwrap_err()
            .contains("--status"));
        assert!(parse_print(&args("--bogus"))
            .unwrap_err()
            .contains("--bogus"));
        assert!(parse_print(&args("--theme"))
            .unwrap_err()
            .contains("needs a value"));
        assert!(parse_print(&args("--shell fish")).is_err());
    }

    #[test]
    fn init_preamble_pins_the_executable_and_quotes_it() {
        let pre = init_preamble(
            Some(std::path::Path::new("C:\\Users\\O'Neil\\rusty-prompt.exe")),
            true,
        );
        assert!(pre.starts_with("$env:RUSTY_UNIX = '1'\n"));
        assert!(pre.contains("$global:RustyPromptExe = 'C:\\Users\\O''Neil\\rusty-prompt.exe'"));
        assert_eq!(init_preamble(None, false), "");
    }

    #[test]
    fn init_prints_the_script_and_rejects_other_shells() {
        let out = run(&args("init pwsh"));
        assert_eq!(out.code, 0);
        assert!(out.stdout.ends_with(PWSH_INIT));
        assert!(
            PWSH_INIT.is_ascii(),
            "Windows PowerShell 5.1 reads BOM-less scripts as ANSI"
        );
        assert!(
            !PWSH_INIT.contains("Write-Host"),
            "the script prints nothing at startup"
        );
        assert_eq!(run(&args("init fish")).code, 2);
        assert_eq!(run(&args("init")).code, 2);
    }

    #[test]
    fn unknown_command_is_a_usage_error() {
        assert_eq!(run(&args("bogus")).code, 2);
        assert_eq!(run(&[]).code, 2);
        assert_eq!(run(&args("help")).code, 0);
        assert!(run(&args("version")).stdout.starts_with("rusty-prompt "));
    }
}
