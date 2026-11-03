//! `--help` and `--version` for every command. The dispatcher answers them (see `run_applet` in
//! `lib.rs`) before the command parses its own options, so no command has to handle them.
//!
//! Only the first argument counts (`ls --help`, `ls --version`): a later `--help` is left to the
//! command, which is what GNU does for option values and operands (`grep -e --help`, `echo a --help`).

use crate::args::RawArg;

/// Usage line of every command, in the order of `applets::APPLETS` (a test checks the names).
const USAGE: &[(&str, &str)] = &[
    ("basename", "basename NAME [SUFFIX]"),
    ("cat", "cat [OPTION]... [FILE]..."),
    ("clear", "clear [-x]"),
    ("cp", "cp [OPTION]... SOURCE... DEST"),
    ("cut", "cut OPTION... [FILE]..."),
    ("date", "date [OPTION]... [+FORMAT]"),
    ("df", "df [OPTION]... [FILE]..."),
    ("diff", "diff [OPTION]... FILE1 FILE2"),
    ("dirname", "dirname [OPTION] NAME..."),
    ("du", "du [OPTION]... [FILE]..."),
    ("echo", "echo [-neE] [STRING]..."),
    ("env", "env [OPTION]... [NAME=VALUE]... [COMMAND [ARG]...]"),
    ("false", "false"),
    ("find", "find [PATH]... [EXPRESSION]"),
    ("grep", "grep [OPTION]... PATTERNS [FILE]..."),
    ("head", "head [OPTION]... [FILE]..."),
    ("less", "less [OPTION]... [FILE]..."),
    ("ln", "ln [OPTION]... TARGET [LINK_NAME]"),
    ("ls", "ls [OPTION]... [FILE]..."),
    ("mkdir", "mkdir [OPTION]... DIRECTORY..."),
    ("mv", "mv [OPTION]... SOURCE... DEST"),
    ("nl", "nl [OPTION]... [FILE]..."),
    ("pwd", "pwd [-LP]"),
    ("realpath", "realpath [OPTION]... FILE..."),
    ("rev", "rev [FILE]..."),
    ("rm", "rm [OPTION]... FILE..."),
    ("sed", "sed [OPTION]... SCRIPT [FILE]..."),
    (
        "seq",
        "seq [OPTION]... LAST | FIRST LAST | FIRST INCREMENT LAST",
    ),
    ("sleep", "sleep NUMBER[SUFFIX]..."),
    ("sort", "sort [OPTION]... [FILE]..."),
    ("stat", "stat [OPTION]... FILE..."),
    ("tail", "tail [OPTION]... [FILE]..."),
    ("tee", "tee [OPTION]... [FILE]..."),
    ("touch", "touch [OPTION]... FILE..."),
    ("tr", "tr [OPTION]... SET1 [SET2]"),
    ("tree", "tree [OPTION]... [DIRECTORY]..."),
    ("true", "true"),
    ("uniq", "uniq [OPTION]... [INPUT [OUTPUT]]"),
    ("wc", "wc [OPTION]... [FILE]..."),
    ("which", "which [-a] NAME..."),
    ("xargs", "xargs [OPTION]... [COMMAND [INITIAL-ARGS]]"),
    ("yes", "yes [STRING]..."),
];

/// The text `name --help` or `name --version` prints, or `None` when the command runs as usual.
pub fn answer(name: &str, raw: &[RawArg]) -> Option<String> {
    let first = raw.first()?.text.as_str();
    // echo prints its operands, so it answers only when these are its one argument (GNU echo does the same).
    if name == "echo" && raw.len() != 1 {
        return None;
    }
    match first {
        "--help" => Some(usage(name)),
        "--version" => Some(format!(
            "{name} (rusty-utils) {}\n",
            env!("CARGO_PKG_VERSION")
        )),
        _ => None,
    }
}

fn usage(name: &str) -> String {
    let synopsis = USAGE
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(name, |(_, s)| s);
    format!("usage: {synopsis}\nRusty's own implementation; the options it accepts are in docs/UNIX.md.\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::applets::APPLETS;

    #[test]
    fn every_command_has_a_usage_line() {
        assert_eq!(USAGE.len(), APPLETS.len());
        for a in APPLETS {
            let text = usage(a.name);
            assert!(text.starts_with(&format!("usage: {}", a.name)), "{text}");
        }
    }

    fn raw(args: &[&str]) -> Vec<RawArg> {
        args.iter()
            .map(|s| RawArg {
                text: s.to_string(),
                pattern: None,
            })
            .collect()
    }

    #[test]
    fn only_the_first_argument_is_answered() {
        assert!(answer("ls", &raw(&["--help"])).is_some());
        assert!(answer("ls", &raw(&["--version"]))
            .unwrap()
            .starts_with("ls (rusty-utils) "));
        assert!(answer("ls", &raw(&["-l", "--help"])).is_none());
        assert!(answer("grep", &raw(&["-e", "--help"])).is_none());
        assert!(answer("ls", &raw(&[])).is_none());
    }

    #[test]
    fn echo_answers_only_alone() {
        assert!(answer("echo", &raw(&["--help"])).is_some());
        assert!(answer("echo", &raw(&["a", "--help"])).is_none());
    }
}
