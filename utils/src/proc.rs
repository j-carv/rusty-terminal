//! Finding and starting programs: `PATH`/`PATHEXT` lookup (shared by `which`, `env`, `xargs`,
//! `find -exec`) and process spawning that routes our own applet names to this very binary.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Executable extensions (lower case, with dot). Empty on Unix.
pub fn pathext() -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let v = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    v.split(';')
        .filter(|e| !e.is_empty())
        .map(|e| e.to_ascii_lowercase())
        .collect()
}

/// Directories of `PATH` (an empty entry means the current directory).
pub fn path_dirs() -> Vec<PathBuf> {
    let Some(p) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    std::env::split_paths(&p)
        .map(|d| {
            if d.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                d
            }
        })
        .collect()
}

fn is_executable(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else {
        return false;
    };
    if !m.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Candidate file names for `name` in one directory (Windows tries the `PATHEXT` extensions).
fn candidates(name: &str, exts: &[String]) -> Vec<String> {
    if exts.is_empty() {
        return vec![name.to_string()];
    }
    let lower = name.to_ascii_lowercase();
    let has_ext = exts.iter().any(|e| lower.ends_with(e.as_str()));
    let mut v = Vec::new();
    if has_ext {
        v.push(name.to_string());
    }
    v.extend(exts.iter().map(|e| format!("{name}{e}")));
    v
}

fn has_sep(name: &str) -> bool {
    name.contains('/') || (cfg!(windows) && name.contains(['\\', ':']))
}

/// Every executable `name` resolves to, in `PATH` order.
pub fn find_all(name: &str) -> Vec<PathBuf> {
    let exts = pathext();
    let dirs = if has_sep(name) {
        vec![PathBuf::new()]
    } else {
        path_dirs()
    };
    let mut found = Vec::new();
    for d in dirs {
        for c in candidates(name, &exts) {
            let p = if has_sep(name) {
                PathBuf::from(&c)
            } else {
                d.join(&c)
            };
            if is_executable(&p) {
                found.push(p);
                break;
            }
        }
    }
    found
}

/// First executable `name` resolves to.
pub fn resolve(name: &str) -> Option<PathBuf> {
    find_all(name).into_iter().next()
}

/// A `Command` for `prog` with `args`. Our own applet names (without a path) run through this
/// executable (`rusty-utils <applet> ...`), so `find -exec cat {} \;` works even when the
/// per-command links are not installed. Wildcard expansion is off in the child: the arguments
/// are already final.
pub fn command(prog: &str, args: &[String]) -> Command {
    if !has_sep(prog) && crate::applets::find(prog).is_some() {
        if let Ok(me) = std::env::current_exe() {
            let mut c = Command::new(me);
            c.arg(prog).args(args).env("RUSTY_NOGLOB", "1");
            return c;
        }
    }
    let target = resolve(prog).unwrap_or_else(|| PathBuf::from(prog));
    let mut c = Command::new(target);
    c.args(args).env("RUSTY_NOGLOB", "1");
    c
}

/// Exit status number the way a shell reports it (128 + signal when killed).
pub fn status_code(s: std::process::ExitStatus) -> i32 {
    if let Some(c) = s.code() {
        return c;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = s.signal() {
            return 128 + sig;
        }
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_names() {
        assert_eq!(candidates("ls", &[]), ["ls"]);
        let exts = vec![".exe".to_string(), ".cmd".to_string()];
        assert_eq!(candidates("ls", &exts), ["ls.exe", "ls.cmd"]);
        assert_eq!(
            candidates("a.EXE", &exts),
            ["a.EXE", "a.EXE.exe", "a.EXE.cmd"]
        );
    }
}
