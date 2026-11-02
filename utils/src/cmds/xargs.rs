//! `xargs`: builds command lines from standard input (`-0 -d -n -L -I -r -t -s -E -a`; `-P` is
//! accepted and the commands run one after the other). Children get `/dev/null` as stdin.

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::proc;
use std::io::{self, Read};
use std::process::Stdio;

const SPEC: &[Opt] = &[
    flag('0', "null"),
    val('d', "delimiter"),
    val('n', "max-args"),
    val('L', "max-lines"),
    val('l', ""),
    val('I', ""),
    optval('i', ""),
    long('\u{100}', "replace", Arg::Opt),
    flag('r', "no-run-if-empty"),
    flag('t', "verbose"),
    val('s', "max-chars"),
    val('P', "max-procs"),
    val('E', ""),
    val('e', ""),
    val('a', "arg-file"),
    flag('x', "exit"),
    long('\u{101}', "eof", Arg::Opt),
];

/// Default budget for one command line, in bytes.
const DEFAULT_MAX: usize = if cfg!(windows) { 30_000 } else { 128 * 1024 };

/// Splits default (blank separated, quote aware) input into items; each item remembers whether
/// it was the last on its input line (for `-L`).
fn split_default(data: &str, eof: Option<&str>) -> Result<Vec<(String, bool)>, String> {
    let mut items: Vec<(String, bool)> = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut chars = data.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                have = true;
                loop {
                    match chars.next() {
                        Some(q) if q == c => break,
                        Some('\n') | None => {
                            let which = if c == '\'' { "single" } else { "double" };
                            return Err(format!("unmatched {which} quote; by default quotes are special to xargs unless you use the -0 option"));
                        }
                        Some(x) => cur.push(x),
                    }
                }
            }
            '\\' => {
                have = true;
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            c if c.is_whitespace() => {
                if have {
                    items.push((std::mem::take(&mut cur), false));
                    have = false;
                }
                if c == '\n' {
                    if let Some(last) = items.last_mut() {
                        last.1 = true;
                    }
                }
            }
            c => {
                have = true;
                cur.push(c);
            }
        }
    }
    if have {
        items.push((cur, true));
    }
    if let Some(e) = eof {
        if let Some(p) = items.iter().position(|(s, _)| s == e) {
            items.truncate(p);
        }
    }
    Ok(items)
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, false) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let num = |c: &mut Ctx, id: char| -> Result<Option<usize>, i32> {
        match p.value(id) {
            None => Ok(None),
            Some(v) => match v.parse::<usize>() {
                Ok(n) if n > 0 => Ok(Some(n)),
                Ok(_) => {
                    c.error(format_args!("value {v} for -{id} option should be >= 1"));
                    Err(1)
                }
                Err(_) => {
                    c.error(format_args!("invalid number \"{v}\" for -{id} option"));
                    Err(1)
                }
            },
        }
    };
    let (max_args, max_lines, max_chars) = match (num(c, 'n'), num(c, 'L'), num(c, 's')) {
        (Ok(n), Ok(l), Ok(s)) => (n, l.or(num_opt(&p, 'l')), s.unwrap_or(DEFAULT_MAX)),
        _ => return 1,
    };
    let replace: Option<String> = p
        .value('I')
        .map(String::from)
        .or_else(|| p.has('i').then(|| p.value('i').unwrap_or("{}").to_string()))
        .or_else(|| {
            p.has('\u{100}')
                .then(|| p.value('\u{100}').unwrap_or("{}").to_string())
        });
    let operands = p.operand_strings();
    let (cmd, initial) = match operands.split_first() {
        Some((c0, rest)) => (c0.clone(), rest.to_vec()),
        None => ("echo".to_string(), Vec::new()),
    };
    let mut raw = Vec::new();
    let read = match p.value('a') {
        Some(f) => std::fs::File::open(f).and_then(|mut fh| fh.read_to_end(&mut raw)),
        None => io::stdin().lock().read_to_end(&mut raw),
    };
    if let Err(e) = read {
        c.plain_error(p.value('a').unwrap_or("stdin"), &e);
        return 1;
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let eof = p.value('E').or(p.value('e')).or(p.value('\u{101}'));
    let items: Vec<(String, bool)> = if p.has('0') || p.value('d').is_some() {
        let delim = if p.has('0') {
            "\0".to_string()
        } else {
            unescape_delim(p.value('d').unwrap_or("\n"))
        };
        let mut v: Vec<&str> = text.split(delim.as_str()).collect();
        if v.last().is_some_and(|l| l.is_empty()) {
            v.pop();
        }
        v.into_iter().map(|s| (s.to_string(), true)).collect()
    } else if replace.is_some() {
        text.lines()
            .map(|l| l.trim_start().to_string())
            .filter(|l| !l.is_empty())
            .map(|l| (l, true))
            .collect()
    } else {
        match split_default(&text, eof) {
            Ok(v) => v,
            Err(e) => {
                c.error(e);
                return 1;
            }
        }
    };
    let mut ctl = Control {
        cmd,
        initial,
        status: 0,
        verbose: p.has('t'),
        stop: false,
    };
    if items.is_empty() {
        if !p.has('r') && replace.is_none() {
            let args = ctl.initial.clone();
            run_one(c, &mut ctl, &args);
        }
        return ctl.status;
    }
    if let Some(rs) = &replace {
        for (item, _) in &items {
            let args: Vec<String> = ctl
                .initial
                .iter()
                .map(|a| a.replace(rs.as_str(), item))
                .collect();
            let cmd = ctl.cmd.replace(rs.as_str(), item);
            let saved = std::mem::replace(&mut ctl.cmd, cmd);
            run_one(c, &mut ctl, &args);
            ctl.cmd = saved;
            if ctl.stop {
                break;
            }
        }
        return ctl.status;
    }
    let base_len: usize =
        ctl.cmd.len() + 1 + ctl.initial.iter().map(|a| a.len() + 1).sum::<usize>();
    let mut batch: Vec<String> = Vec::new();
    let (mut size, mut lines) = (base_len, 0usize);
    for (item, end_of_line) in items {
        let add = item.len() + 1;
        if !batch.is_empty()
            && (size + add > max_chars || max_args.is_some_and(|n| batch.len() >= n))
        {
            flush(c, &mut ctl, &mut batch);
            (size, lines) = (base_len, 0);
            if ctl.stop {
                return ctl.status;
            }
        }
        size += add;
        batch.push(item);
        if end_of_line {
            lines += 1;
            if max_lines.is_some_and(|l| lines >= l) {
                flush(c, &mut ctl, &mut batch);
                (size, lines) = (base_len, 0);
                if ctl.stop {
                    return ctl.status;
                }
            }
        }
    }
    flush(c, &mut ctl, &mut batch);
    ctl.status
}

fn num_opt(p: &opts::Parsed, id: char) -> Option<usize> {
    p.value(id).and_then(|v| v.parse().ok())
}

fn unescape_delim(d: &str) -> String {
    match d {
        "\\n" => "\n".into(),
        "\\t" => "\t".into(),
        "\\0" => "\0".into(),
        other => other.to_string(),
    }
}

struct Control {
    cmd: String,
    initial: Vec<String>,
    status: i32,
    verbose: bool,
    stop: bool,
}

fn flush(c: &mut Ctx, ctl: &mut Control, batch: &mut Vec<String>) {
    if batch.is_empty() {
        return;
    }
    let mut args = ctl.initial.clone();
    args.append(batch);
    run_one(c, ctl, &args);
}

fn run_one(c: &mut Ctx, ctl: &mut Control, args: &[String]) {
    if ctl.verbose {
        c.out.sync();
        eprintln!(
            "{}{}{}",
            ctl.cmd,
            if args.is_empty() { "" } else { " " },
            args.join(" ")
        );
    }
    c.out.sync();
    match proc::command(&ctl.cmd, args).stdin(Stdio::null()).status() {
        Ok(s) => match s.code() {
            Some(0) => {}
            Some(255) => {
                c.error(format_args!(
                    "{}: exited with status 255; aborting",
                    ctl.cmd
                ));
                ctl.status = 124;
                ctl.stop = true;
            }
            Some(_) => {
                if ctl.status == 0 {
                    ctl.status = 123;
                }
            }
            None => {
                c.error(format_args!("{}: terminated by signal", ctl.cmd));
                ctl.status = 125;
                ctl.stop = true;
            }
        },
        Err(e) => {
            c.error(format_args!("{}: {}", ctl.cmd, fsx::err_text(&e)));
            ctl.status = if e.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            };
            ctl.stop = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(s: &str) -> Vec<String> {
        split_default(s, None)
            .unwrap()
            .into_iter()
            .map(|(a, _)| a)
            .collect()
    }

    #[test]
    fn default_splitting() {
        assert_eq!(items("a b\nc\td"), ["a", "b", "c", "d"]);
        assert_eq!(items("'a b' \"c d\" e\\ f"), ["a b", "c d", "e f"]);
        assert_eq!(items("  \n  "), Vec::<String>::new());
        assert_eq!(items("''"), [""]);
        assert!(split_default("'oops", None).is_err());
        let v = split_default("a b\nc\n", None).unwrap();
        assert_eq!(
            v,
            [("a".into(), false), ("b".into(), true), ("c".into(), true)]
        );
        let v = split_default("a b STOP c", Some("STOP")).unwrap();
        assert_eq!(v.len(), 2);
    }
}
