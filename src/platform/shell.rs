//! Choosing and starting the shell of a tab.
//!
//! * **Detection.** `[shell] program = auto` (the default) picks `pwsh.exe`, then
//!   `powershell.exe`, then `cmd.exe`, searching `PATH` and the standard install folders. Any
//!   other value is a command line that is used as written.
//! * **Unix commands.** With `[shell] unix_tools` the folder `bin\` of the Rusty install (the
//!   one that holds `rusty-utils.exe`) goes in front of the child's `PATH`.
//! * **PowerShell scripts.** For `pwsh` and `powershell`, `[shell] unix_aliases` and
//!   `[shell] rusty_prompt` start the shell with `-NoLogo -NoExit -Command ". '<script>'"`
//!   so the scripts of the install are dot-sourced; a command line that already runs a command
//!   or a file is left alone.
//!
//! Everything here is a pure function of its inputs (the environment and the file system are
//! passed in as closures), so the rules are tested without a shell installed.

use crate::core::config::Shell;
use crate::platform::spawn::quote_arg;
use std::path::{Path, PathBuf};

/// Value of `[shell] program` that asks for detection.
pub const AUTO: &str = "auto";

/// Where the pieces of a Rusty install were found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Install {
    /// Folder that holds `rusty-utils.exe` and one link per command.
    pub bin: Option<PathBuf>,
    /// `rusty-unix.ps1`, the script that removes the PowerShell aliases that hide the commands.
    pub aliases: Option<PathBuf>,
    /// `shell\rusty-init.ps1`, the prompt and shell integration script.
    pub init: Option<PathBuf>,
    /// `rusty-prompt.exe`, passed to the init script so it does not depend on `PATH`.
    pub prompt_exe: Option<PathBuf>,
}

/// Looks for the install next to the executable (`exe_dir`), then in
/// `%LOCALAPPDATA%\Programs\Rusty` (`local_app_data`). Every piece is searched on its own, so a
/// partial install still gives what it has.
pub fn find_install(
    exe_dir: Option<&Path>,
    local_app_data: Option<&Path>,
    exists: &dyn Fn(&Path) -> bool,
) -> Install {
    let dirs: Vec<PathBuf> = exe_dir
        .map(Path::to_path_buf)
        .into_iter()
        .chain(local_app_data.map(|d| d.join("Programs").join("Rusty")))
        .collect();
    let first = |relative: &[&str]| -> Option<PathBuf> {
        dirs.iter()
            .map(|d| relative.iter().fold(d.clone(), |p, part| p.join(part)))
            .find(|p| exists(p))
    };
    Install {
        bin: first(&["bin", "rusty-utils.exe"]).and_then(|p| p.parent().map(Path::to_path_buf)),
        aliases: first(&["rusty-unix.ps1"]),
        init: first(&["shell", "rusty-init.ps1"]),
        prompt_exe: first(&["bin", "rusty-prompt.exe"]),
    }
}

/// The first of `names` found in the `PATH` directories (`path`, `;` separated), then in the
/// `fallbacks` folders.
fn find_program(
    names: &[&str],
    path: &str,
    fallbacks: &[PathBuf],
    exists: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let on_path = path
        .split(';')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| PathBuf::from(d.trim_matches('"')));
    on_path
        .chain(fallbacks.iter().cloned())
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|candidate| exists(candidate))
}

/// The shell that `auto` stands for: `pwsh.exe`, `powershell.exe`, `cmd.exe`, in this order, as
/// a full path; plain `cmd.exe` when none of them can be found.
pub fn detect_shell(
    env: &dyn Fn(&str) -> Option<String>,
    exists: &dyn Fn(&Path) -> bool,
) -> String {
    let path = env("PATH").unwrap_or_default();
    let folders = |vars: &[&str], tails: &[&str]| -> Vec<PathBuf> {
        vars.iter()
            .filter_map(|v| env(v))
            .flat_map(|base| {
                tails
                    .iter()
                    .map(move |t| PathBuf::from(&base).join(t))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let pwsh_dirs = folders(
        &["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"],
        &["PowerShell\\7", "PowerShell\\7-preview"],
    )
    .into_iter()
    .chain(folders(&["LOCALAPPDATA"], &["Microsoft\\WindowsApps"]))
    .collect::<Vec<_>>();
    if let Some(p) = find_program(&["pwsh.exe"], &path, &pwsh_dirs, exists) {
        return p.display().to_string();
    }
    let ps5_dirs = folders(
        &["SystemRoot", "windir"],
        &["System32\\WindowsPowerShell\\v1.0"],
    );
    if let Some(p) = find_program(&["powershell.exe"], &path, &ps5_dirs, exists) {
        return p.display().to_string();
    }
    let cmd_dirs = folders(&["SystemRoot", "windir"], &["System32"]);
    if let Some(p) = env("ComSpec").map(PathBuf::from).filter(|p| exists(p)) {
        return p.display().to_string();
    }
    match find_program(&["cmd.exe"], &path, &cmd_dirs, exists) {
        Some(p) => p.display().to_string(),
        None => "cmd.exe".to_string(),
    }
}

/// The program of a command line (first word, quoted or not), without its arguments.
pub fn program_of(cmdline: &str) -> String {
    let cmd = cmdline.trim_start();
    match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or("").to_string(),
        None => cmd.split_whitespace().next().unwrap_or("").to_string(),
    }
}

/// Lower-case file stem of a program path (`C:\...\PWSH.EXE` is `pwsh`).
fn stem_of(program: &str) -> String {
    let file = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    stem.to_ascii_lowercase()
}

/// True for `pwsh` and `powershell`.
pub fn is_powershell(cmdline: &str) -> bool {
    matches!(
        stem_of(&program_of(cmdline)).as_str(),
        "pwsh" | "powershell"
    )
}

/// The arguments of a command line after the program, split with the rules of the C runtime
/// (quotes group, backslashes before a quote escape it).
fn split_args(cmdline: &str) -> Vec<String> {
    let cmd = cmdline.trim_start();
    let rest = match cmd.strip_prefix('"') {
        Some(rest) => rest.split_once('"').map_or("", |(_, tail)| tail),
        None => cmd
            .split_once(char::is_whitespace)
            .map_or("", |(_, tail)| tail),
    };
    let mut args = Vec::new();
    let mut cur = String::new();
    let (mut in_quotes, mut started, mut backslashes) = (false, false, 0usize);
    for c in rest.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                cur.extend(std::iter::repeat_n('\\', backslashes / 2));
                if backslashes % 2 == 1 {
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
                backslashes = 0;
                started = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                cur.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                if started {
                    args.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                cur.push(c);
                started = true;
            }
        }
    }
    cur.extend(std::iter::repeat_n('\\', backslashes));
    if started {
        args.push(cur);
    }
    args
}

/// True when the PowerShell arguments already say what to run (`-Command`, `-File`,
/// `-EncodedCommand`, any abbreviation of them): a session that runs one thing is not ours to
/// extend.
fn runs_something(args: &[String]) -> bool {
    args.iter().any(|a| {
        let Some(name) = a.strip_prefix(['-', '/']) else {
            return false;
        };
        let name = name.to_ascii_lowercase();
        let is_abbrev = |full: &str, min: usize| name.len() >= min && full.starts_with(&name);
        is_abbrev("command", 1)
            || is_abbrev("file", 1)
            || is_abbrev("encodedcommand", 1)
            || name == "ec"
    })
}

/// PowerShell single-quoted string literal of `text`.
fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The statements that load the install's scripts, in order; empty when none is wanted or found.
fn startup_statements(shell: &Shell, install: &Install) -> Vec<String> {
    let mut out = Vec::new();
    if shell.unix_aliases {
        if let Some(script) = &install.aliases {
            out.push(format!(". {}", ps_quote(&script.display().to_string())));
        }
    }
    if shell.rusty_prompt {
        if let Some(init) = &install.init {
            if let Some(exe) = &install.prompt_exe {
                let exe = ps_quote(&exe.display().to_string());
                out.push(format!("$global:RustyPromptExe = {exe}"));
            }
            out.push(format!(". {}", ps_quote(&init.display().to_string())));
        }
    }
    out
}

/// `cmdline` with the install's PowerShell scripts loaded at start-up (see the module docs).
/// Other shells, and PowerShell command lines that run a command or a file, come back as given.
pub fn with_startup_scripts(cmdline: &str, shell: &Shell, install: &Install) -> String {
    let statements = startup_statements(shell, install);
    if statements.is_empty() || !is_powershell(cmdline) {
        return cmdline.to_string();
    }
    let args = split_args(cmdline);
    if runs_something(&args) {
        return cmdline.to_string();
    }
    let has = |flag: &str| args.iter().any(|a| a.eq_ignore_ascii_case(flag));
    let mut line = cmdline.trim_end().to_string();
    if !has("-NoLogo") {
        line.push_str(" -NoLogo");
    }
    if !has("-NoExit") {
        line.push_str(" -NoExit");
    }
    line.push_str(" -Command ");
    line.push_str(&quote_arg(&statements.join("; ")));
    line
}

/// The command line of a new tab and the folder to put in front of its `PATH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Full command line.
    pub cmdline: String,
    /// `<install>\bin`, when the Unix commands are wanted and installed.
    pub path_prefix: Option<PathBuf>,
}

/// What `[shell]` says for a tab that runs `command` (a profile's command; `None` for the
/// default shell).
pub fn plan_launch(
    shell: &Shell,
    command: Option<&str>,
    install: &Install,
    env: &dyn Fn(&str) -> Option<String>,
    exists: &dyn Fn(&Path) -> bool,
) -> Launch {
    let base = match command {
        Some(c) if !c.trim().is_empty() => c.trim().to_string(),
        _ if shell.program.trim().is_empty() || shell.program.trim() == AUTO => {
            quote_arg(&detect_shell(env, exists))
        }
        _ => shell.program.clone(),
    };
    Launch {
        cmdline: with_startup_scripts(&base, shell, install),
        path_prefix: install.bin.clone().filter(|_| shell.unix_tools),
    }
}

/// `plan_launch` against the real environment and file system.
pub fn launch_for(shell: &Shell, command: Option<&str>) -> Launch {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let exists = |p: &Path| p.is_file();
    let install = find_install(exe_dir.as_deref(), local.as_deref(), &exists);
    plan_launch(shell, command, &install, &|name| env_var(name), &exists)
}

/// The shell `auto` stands for, on this computer.
pub fn detect_default() -> String {
    detect_shell(&|name| env_var(name), &|p| p.is_file())
}

/// The plain command line of `[shell] program` (detection for `auto`), for the modes that run
/// one fixed program and never touch its start-up (headless, screenshot).
pub fn default_command(shell: &Shell) -> String {
    match shell.program.trim() {
        "" | AUTO => quote_arg(&detect_default()),
        program => program.to_string(),
    }
}

/// An environment variable, found regardless of case (the Windows way) and with its original
/// spelling of the value.
fn env_var(name: &str) -> Option<String> {
    std::env::vars_os()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn files(list: &[&str]) -> HashSet<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect();
        move |k| map.get(&k.to_ascii_lowercase()).cloned()
    }

    const ENV: &[(&str, &str)] = &[
        ("PATH", r"C:\tools;C:\Windows\System32"),
        ("ProgramFiles", r"C:\Program Files"),
        ("SystemRoot", r"C:\Windows"),
        ("ComSpec", r"C:\Windows\System32\cmd.exe"),
        ("LOCALAPPDATA", r"C:\Users\dev\AppData\Local"),
    ];

    fn detect(present: &[&str]) -> String {
        let set = files(present);
        detect_shell(&env_of(ENV), &|p| set.contains(p))
    }

    #[test]
    fn detection_prefers_pwsh_then_windows_powershell_then_cmd() {
        let cmd = r"C:\Windows\System32\cmd.exe";
        let ps5 = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
        let pwsh = r"C:\Program Files\PowerShell\7\pwsh.exe";
        assert_eq!(detect(&[cmd, ps5, pwsh]), pwsh);
        assert_eq!(detect(&[cmd, ps5]), ps5);
        assert_eq!(detect(&[cmd]), cmd);
        assert_eq!(detect(&[]), "cmd.exe");
    }

    #[test]
    fn detection_searches_path_before_the_standard_folders() {
        let on_path = r"C:\tools\pwsh.exe";
        let standard = r"C:\Program Files\PowerShell\7\pwsh.exe";
        assert_eq!(detect(&[standard, on_path]), on_path);
        // The Store alias lives in WindowsApps, which is also on most users' PATH.
        let alias = r"C:\Users\dev\AppData\Local\Microsoft\WindowsApps\pwsh.exe";
        assert_eq!(detect(&[alias]), alias);
    }

    #[test]
    fn install_is_found_next_to_the_exe_or_in_the_user_folder() {
        let present = files(&[
            r"C:\Rusty\bin\rusty-utils.exe",
            r"C:\Rusty\rusty-unix.ps1",
            r"C:\Users\dev\AppData\Local\Programs\Rusty\shell\rusty-init.ps1",
            r"C:\Users\dev\AppData\Local\Programs\Rusty\bin\rusty-prompt.exe",
        ]);
        let found = find_install(
            Some(Path::new(r"C:\Rusty")),
            Some(Path::new(r"C:\Users\dev\AppData\Local")),
            &|p| present.contains(p),
        );
        assert_eq!(found.bin.as_deref(), Some(Path::new(r"C:\Rusty\bin")));
        assert_eq!(
            found.aliases.as_deref(),
            Some(Path::new(r"C:\Rusty\rusty-unix.ps1"))
        );
        assert_eq!(
            found.init.as_deref(),
            Some(Path::new(
                r"C:\Users\dev\AppData\Local\Programs\Rusty\shell\rusty-init.ps1"
            ))
        );
        assert!(found.prompt_exe.is_some());
        assert_eq!(
            find_install(Some(Path::new(r"C:\Nowhere")), None, &|_| false),
            Install::default()
        );
    }

    fn shell(unix_tools: bool, aliases: bool, prompt: bool) -> Shell {
        Shell {
            program: AUTO.into(),
            unix_tools,
            unix_aliases: aliases,
            rusty_prompt: prompt,
        }
    }

    fn install() -> Install {
        Install {
            bin: Some(PathBuf::from(r"C:\Rusty\bin")),
            aliases: Some(PathBuf::from(r"C:\Program Files\Rusty\rusty-unix.ps1")),
            init: Some(PathBuf::from(
                r"C:\Program Files\Rusty\shell\rusty-init.ps1",
            )),
            prompt_exe: Some(PathBuf::from(r"C:\Rusty\bin\rusty-prompt.exe")),
        }
    }

    #[test]
    fn powershell_starts_with_the_alias_script_dot_sourced() {
        let line = with_startup_scripts("pwsh.exe", &shell(true, true, false), &install());
        assert_eq!(
            line,
            r#"pwsh.exe -NoLogo -NoExit -Command ". 'C:\Program Files\Rusty\rusty-unix.ps1'""#
        );
        let line = with_startup_scripts(
            r#""C:\Program Files\PowerShell\7\pwsh.exe""#,
            &shell(true, true, false),
            &install(),
        );
        assert!(line
            .starts_with(r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoLogo -NoExit -Command "#));
    }

    #[test]
    fn the_prompt_script_is_opt_in_and_follows_the_aliases() {
        let line = with_startup_scripts("powershell.exe", &shell(true, true, true), &install());
        assert_eq!(
            line,
            "powershell.exe -NoLogo -NoExit -Command \". 'C:\\Program Files\\Rusty\\rusty-unix.ps1'; \
             $global:RustyPromptExe = 'C:\\Rusty\\bin\\rusty-prompt.exe'; \
             . 'C:\\Program Files\\Rusty\\shell\\rusty-init.ps1'\""
        );
        let only_prompt = with_startup_scripts("pwsh", &shell(true, false, true), &install());
        assert!(!only_prompt.contains("rusty-unix.ps1"));
        assert!(only_prompt.contains("rusty-init.ps1"));
        // Nothing wanted, nothing added.
        assert_eq!(
            with_startup_scripts("pwsh", &shell(true, false, false), &install()),
            "pwsh"
        );
    }

    #[test]
    fn user_arguments_are_merged_not_duplicated_or_overridden() {
        let sh = shell(true, true, false);
        let line = with_startup_scripts("pwsh.exe -NoProfile -NoLogo", &sh, &install());
        assert_eq!(line.matches("-NoLogo").count(), 1, "{line}");
        assert!(
            line.starts_with("pwsh.exe -NoProfile -NoLogo -NoExit -Command "),
            "{line}"
        );
        let line = with_startup_scripts("pwsh.exe -noexit", &sh, &install());
        assert_eq!(
            line.to_ascii_lowercase().matches("-noexit").count(),
            1,
            "{line}"
        );
        // The user already says what to run: hands off.
        for own in [
            "pwsh.exe -Command Get-Date",
            "pwsh.exe -c dir",
            "pwsh.exe -File x.ps1",
            "pwsh.exe -EncodedCommand AAAA",
            "powershell.exe -command \"ls\"",
        ] {
            assert_eq!(with_startup_scripts(own, &sh, &install()), own);
        }
        // Not PowerShell: untouched.
        assert_eq!(
            with_startup_scripts("cmd.exe /k dir", &sh, &install()),
            "cmd.exe /k dir"
        );
        assert_eq!(with_startup_scripts("wsl.exe", &sh, &install()), "wsl.exe");
    }

    #[test]
    fn paths_with_quotes_stay_one_literal() {
        let mut inst = install();
        inst.aliases = Some(PathBuf::from(r"C:\Users\O'Brien\Rusty\rusty-unix.ps1"));
        let line = with_startup_scripts("pwsh.exe", &shell(true, true, false), &inst);
        assert!(line.contains(r"O''Brien"), "{line}");
        // Round trip: the command text is one argument and reads back as written.
        let args = split_args(&line);
        let command = &args[args.iter().position(|a| a == "-Command").unwrap() + 1];
        assert_eq!(command, r". 'C:\Users\O''Brien\Rusty\rusty-unix.ps1'");
    }

    #[test]
    fn arguments_split_like_the_c_runtime() {
        assert_eq!(
            split_args(r#"pwsh.exe -a "b c" d\"e "f\\" g"#),
            ["-a", "b c", "d\"e", "f\\", "g"]
        );
        assert_eq!(split_args(r#""C:\a b\x.exe" one"#), ["one"]);
        assert!(split_args("pwsh").is_empty());
    }

    #[test]
    fn the_launch_plan_follows_the_shell_section() {
        let set = files(&[r"C:\Windows\System32\cmd.exe"]);
        let env = env_of(ENV);
        let exists = |p: &Path| set.contains(p);
        // auto: detected, quoted when needed, PATH prefix only with unix_tools.
        let launch = plan_launch(&shell(true, true, false), None, &install(), &env, &exists);
        assert_eq!(launch.cmdline, r"C:\Windows\System32\cmd.exe");
        assert_eq!(
            launch.path_prefix.as_deref(),
            Some(Path::new(r"C:\Rusty\bin"))
        );
        let off = plan_launch(&shell(false, true, false), None, &install(), &env, &exists);
        assert_eq!(off.path_prefix, None);
        // An explicit program wins over detection.
        let mut explicit = shell(true, true, false);
        explicit.program = "wsl.exe -d Ubuntu".into();
        let launch = plan_launch(&explicit, None, &install(), &env, &exists);
        assert_eq!(launch.cmdline, "wsl.exe -d Ubuntu");
        // A profile command wins over both.
        let launch = plan_launch(
            &explicit,
            Some("pwsh.exe -NoProfile"),
            &install(),
            &env,
            &exists,
        );
        assert!(launch
            .cmdline
            .starts_with("pwsh.exe -NoProfile -NoLogo -NoExit"));
    }

    #[test]
    fn program_and_shell_names_are_read_from_command_lines() {
        assert_eq!(
            program_of(r#""C:\Program Files\x\pwsh.exe" -NoLogo"#),
            r"C:\Program Files\x\pwsh.exe"
        );
        assert_eq!(program_of("  cmd.exe /k"), "cmd.exe");
        assert!(is_powershell(r"C:\PowerShell\7\PWSH.EXE -NoLogo"));
        assert!(is_powershell("powershell"));
        assert!(!is_powershell("cmd.exe"));
        assert!(!is_powershell("pwsh-preview-tool.exe"));
    }
}
