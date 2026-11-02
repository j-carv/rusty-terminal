//! Starting other processes that are not a terminal child: another Rusty window (the "+"
//! button, the settings window). Plain `CreateProcessW`, no pseudo console, nothing inherited.

use crate::sys::kernel32::{self as k32};
use crate::sys::{last_error, to_wide, OwnedHandle};
use std::io;
use std::path::Path;
use std::ptr::null;

/// `arg` quoted for a Windows command line (the rules of the C runtime's argument parser):
/// quotes only when needed, backslashes doubled in front of a quote or the closing quote.
pub fn quote_arg(arg: &str) -> String {
    let plain = !arg.is_empty() && !arg.contains([' ', '\t', '"']);
    if plain {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// The command line that runs `exe` with `args`.
pub fn command_line(exe: &Path, args: &[String]) -> String {
    let mut line = quote_arg(&exe.display().to_string());
    for arg in args {
        line.push(' ');
        line.push_str(&quote_arg(arg));
    }
    line
}

/// Starts `exe` with `args` as an independent process.
pub fn launch(exe: &Path, args: &[String]) -> io::Result<()> {
    let mut line = to_wide(&command_line(exe, args));
    // SAFETY: all-zero is valid for these plain structs (null pointers, zero integers).
    let mut si: k32::StartupInfoW = unsafe { std::mem::zeroed() };
    si.cb = size_of::<k32::StartupInfoW>() as u32;
    // SAFETY: as above.
    let mut pi: k32::ProcessInformation = unsafe { std::mem::zeroed() };
    // SAFETY: `line` is a mutable NUL-terminated UTF-16 buffer; `si` is a valid STARTUPINFOW
    // with its size set and `pi` a live out-structure; no handles are inherited and the
    // application name is taken from the command line.
    let ok = unsafe {
        k32::CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            0,
            null(),
            null(),
            &mut si,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    // SAFETY: CreateProcessW succeeded; both handles are fresh and only we own them. We do
    // not wait for the process, so they are closed right away.
    unsafe {
        drop(OwnedHandle::from_raw(pi.process));
        drop(OwnedHandle::from_raw(pi.thread));
    }
    Ok(())
}

/// The settings program, installed next to the terminal.
pub const SETTINGS_TOOL: &str = "rusty-config.exe";
/// Size of the settings window in cells.
const SETTINGS_SIZE: &str = "100x30";
/// What the settings window shows when the tool is not there: one line, then any key closes it.
const MISSING_TOOL: &str =
    "cmd.exe /d /c \"echo rusty-config.exe was not found next to rterm.exe. & pause >nul\"";

/// Arguments for a new Rusty window that runs the settings tool in `exe_dir` on `config` (the
/// tool gets the path whether or not the file exists yet). `window_config` is what the new
/// window itself follows (`--config <file>`, or nothing). With `tool_found` false the window
/// shows a short message instead.
pub fn settings_args(
    exe_dir: &Path,
    tool_found: bool,
    config: Option<&Path>,
    window_config: &[String],
) -> Vec<String> {
    let tool_args: Vec<String> = config
        .map(|c| vec!["--config".to_string(), c.display().to_string()])
        .unwrap_or_default();
    let cmd = if tool_found {
        command_line(&exe_dir.join(SETTINGS_TOOL), &tool_args)
    } else {
        MISSING_TOOL.to_string()
    };
    let mut args = vec![
        "--cmd".to_string(),
        cmd,
        "--size".to_string(),
        SETTINGS_SIZE.to_string(),
    ];
    args.extend_from_slice(window_config);
    args
}

/// Starts another copy of this executable with `args`.
pub fn launch_self(args: &[String]) -> io::Result<()> {
    launch(&std::env::current_exe()?, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_like_the_c_runtime_expects() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote_arg(r"C:\dir\"), r"C:\dir\");
        assert_eq!(quote_arg(r"C:\my dir\"), r#""C:\my dir\\""#);
        assert_eq!(quote_arg(r#"a\"b c"#), r#""a\\\"b c""#);
    }

    #[test]
    fn command_line_quotes_the_program_and_each_argument() {
        let line = command_line(
            Path::new(r"C:\Program Files\Rusty\rterm.exe"),
            &["--cmd".to_string(), "cmd.exe /k dir".to_string()],
        );
        assert_eq!(
            line,
            r#""C:\Program Files\Rusty\rterm.exe" --cmd "cmd.exe /k dir""#
        );
    }

    #[test]
    fn settings_window_runs_the_tool_on_the_config_or_shows_a_message() {
        let dir = Path::new(r"C:\Program Files\Rusty");
        let conf = Path::new(r"C:\Users\dev\rusty.conf");
        let own = vec!["--config".to_string(), conf.display().to_string()];
        let args = settings_args(dir, true, Some(conf), &own);
        assert_eq!(
            args,
            [
                "--cmd",
                r#""C:\Program Files\Rusty\rusty-config.exe" --config C:\Users\dev\rusty.conf"#,
                "--size",
                "100x30",
                "--config",
                r"C:\Users\dev\rusty.conf",
            ]
        );
        // No config file known: the tool picks its own, the window follows the default.
        let args = settings_args(dir, true, None, &[]);
        assert_eq!(args[1], r#""C:\Program Files\Rusty\rusty-config.exe""#);
        assert_eq!(args.len(), 4);
        // Tool missing: a message, no tool path.
        let args = settings_args(dir, false, Some(conf), &[]);
        assert!(
            args[1].contains("rusty-config.exe was not found"),
            "{args:?}"
        );
        assert!(!args[1].contains("Program Files"));
    }

    #[test]
    fn launching_a_missing_program_is_an_error_not_a_panic() {
        assert!(launch(Path::new(r"C:\no\such\program.exe"), &[]).is_err());
    }
}
