//! `find`: paths and an expression of tests, actions and operators (`( ) ! -not -a -and -o -or`).
//!
//! Tests: `-name -iname -path -ipath -wholename -regex -iregex -type -size -mtime -atime -ctime
//! -mmin -amin -cmin -newer -empty -perm -true -false -links`. Actions: `-print -print0 -printf
//! -delete -exec ;|+ -execdir -prune -quit -ls`. Options: `-maxdepth -mindepth -depth -xdev -L -H -P`.
//! Without an action the whole expression is followed by `-print`.

use crate::ctx::Ctx;
use crate::fsx::{self, Info, Kind, Time};
use crate::glob;
use crate::proc;
use crate::regex::{Options, Regex, Syntax};
use std::fs;

/// Everything a test can look at for one file.
struct Entry<'a> {
    path: &'a str,
    /// Where the starting point ends in `path` (for `%P`).
    start_len: usize,
    depth: usize,
    info: &'a Info,
}

#[derive(Clone, Copy, PartialEq)]
enum Cmp {
    Less,
    Equal,
    Greater,
}

enum Test {
    Name(String, bool),
    Path(String, bool),
    Regex(Regex),
    Type(Vec<char>),
    Size(Cmp, u64, u64),
    Time {
        field: char,
        cmp: Cmp,
        n: i64,
        unit: i64,
    },
    Newer(Time),
    Empty,
    Perm(char, u32),
    Links(Cmp, u64),
    True,
    False,
}

enum Action {
    Print,
    Print0,
    Printf(String),
    Delete,
    Exec {
        argv: Vec<String>,
        batch: bool,
        id: usize,
    },
    Prune,
    Quit,
    Ls,
}

enum Expr {
    Test(Test),
    Action(Action),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

struct Opts {
    maxdepth: usize,
    mindepth: usize,
    depth_first: bool,
    follow: bool,
    follow_cmdline: bool,
}

struct Parser<'a> {
    args: &'a [String],
    i: usize,
    opts: Opts,
    /// Number of `-exec ... +` commands (each keeps a batch).
    batches: usize,
    has_action: bool,
    parens: usize,
}

type PResult<T> = Result<T, String>;

fn parse_cmp_num(s: &str) -> PResult<(Cmp, &str)> {
    Ok(match s.as_bytes().first() {
        Some(b'+') => (Cmp::Greater, &s[1..]),
        Some(b'-') => (Cmp::Less, &s[1..]),
        _ => (Cmp::Equal, s),
    })
}

fn parse_size(s: &str) -> PResult<Test> {
    let (cmp, rest) = parse_cmp_num(s)?;
    let (digits, unit) = match rest.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((i, _)) => rest.split_at(i),
        None => (rest, "b"),
    };
    let n: u64 = digits
        .parse()
        .map_err(|_| format!("invalid -size type `{unit}'"))?;
    let unit = match unit {
        "b" | "" => 512,
        "c" => 1,
        "w" => 2,
        "k" => 1024,
        "M" => 1 << 20,
        "G" => 1 << 30,
        _ => return Err(format!("invalid -size type `{unit}'")),
    };
    Ok(Test::Size(cmp, n, unit))
}

fn parse_mode(s: &str) -> PResult<(char, u32)> {
    let (kind, digits) = match s.chars().next() {
        Some(c @ ('-' | '/')) => (c, &s[1..]),
        _ => ('=', s),
    };
    let m = u32::from_str_radix(digits, 8).map_err(|_| format!("invalid mode `{s}'"))?;
    Ok((kind, m))
}

impl Parser<'_> {
    fn peek(&self) -> Option<&str> {
        self.args.get(self.i).map(String::as_str)
    }

    fn value(&mut self, name: &str) -> PResult<String> {
        let v = self
            .args
            .get(self.i)
            .cloned()
            .ok_or_else(|| format!("missing argument to `{name}'"))?;
        self.i += 1;
        Ok(v)
    }

    fn or(&mut self) -> PResult<Expr> {
        let mut left = self.and()?;
        while matches!(self.peek(), Some("-o" | "-or")) {
            self.i += 1;
            let right = self.and()?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and(&mut self) -> PResult<Expr> {
        let mut left = self.unary()?;
        loop {
            match self.peek() {
                None | Some("-o" | "-or" | ")") => return Ok(left),
                Some("-a" | "-and") => self.i += 1,
                _ => {}
            }
            let right = self.unary()?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> PResult<Expr> {
        match self.peek() {
            Some("!" | "-not") => {
                self.i += 1;
                Ok(Expr::Not(Box::new(self.unary()?)))
            }
            Some("(") => {
                self.i += 1;
                self.parens += 1;
                let e = self.or()?;
                if self.peek() != Some(")") {
                    return Err("invalid expression; I was expecting to find a ')' somewhere but did not see one.".into());
                }
                self.i += 1;
                self.parens -= 1;
                Ok(e)
            }
            Some(")") => Err("invalid expression; you have too many ')'".into()),
            Some(_) => self.primary(),
            None => Err("invalid expression; expected a predicate".into()),
        }
    }

    fn primary(&mut self) -> PResult<Expr> {
        let name = self.args[self.i].clone();
        self.i += 1;
        let t = |t: Test| Ok(Expr::Test(t));
        let act = |p: &mut Parser, a: Action| {
            p.has_action = true;
            Ok(Expr::Action(a))
        };
        match name.as_str() {
            "-name" => t(Test::Name(self.value(&name)?, false)),
            "-iname" => t(Test::Name(self.value(&name)?, true)),
            "-path" | "-wholename" => t(Test::Path(self.value(&name)?, false)),
            "-ipath" | "-iwholename" => t(Test::Path(self.value(&name)?, true)),
            "-regex" | "-iregex" => {
                let pat = self.value(&name)?;
                let o = Options {
                    syntax: Syntax::Basic,
                    icase: name == "-iregex",
                    line: true,
                    ..Options::default()
                };
                Regex::new(&[pat], &o).map(Test::Regex).map(Expr::Test)
            }
            "-type" => {
                let v = self.value(&name)?;
                let kinds: Vec<char> = v.split(',').flat_map(str::chars).collect();
                if kinds.iter().any(|c| !"fdlpsbc".contains(*c)) {
                    return Err(format!("Unknown argument to -type: {v}"));
                }
                t(Test::Type(kinds))
            }
            "-size" => {
                let v = self.value(&name)?;
                parse_size(&v).map(Expr::Test)
            }
            "-mtime" | "-atime" | "-ctime" | "-mmin" | "-amin" | "-cmin" => {
                let v = self.value(&name)?;
                let (cmp, digits) = parse_cmp_num(&v)?;
                let n: i64 = digits
                    .parse()
                    .map_err(|_| format!("invalid argument `{v}' to `{name}'"))?;
                let unit = if name.ends_with("min") { 60 } else { 86_400 };
                t(Test::Time {
                    field: name.as_bytes()[1] as char,
                    cmp,
                    n,
                    unit,
                })
            }
            "-newer" => {
                let f = self.value(&name)?;
                let info = fsx::stat(&f).map_err(|e| format!("'{f}': {}", fsx::err_text(&e)))?;
                t(Test::Newer(info.mtime))
            }
            "-empty" => t(Test::Empty),
            "-perm" => {
                let v = self.value(&name)?;
                parse_mode(&v).map(|(k, m)| Expr::Test(Test::Perm(k, m)))
            }
            "-links" => {
                let v = self.value(&name)?;
                let (cmp, digits) = parse_cmp_num(&v)?;
                let n = digits
                    .parse()
                    .map_err(|_| format!("invalid argument `{v}' to `-links'"))?;
                t(Test::Links(cmp, n))
            }
            "-true" => t(Test::True),
            "-false" => t(Test::False),
            "-print" => act(self, Action::Print),
            "-print0" => act(self, Action::Print0),
            "-printf" => {
                let f = self.value(&name)?;
                act(self, Action::Printf(f))
            }
            "-ls" => act(self, Action::Ls),
            "-delete" => {
                self.opts.depth_first = true;
                act(self, Action::Delete)
            }
            "-prune" => act(self, Action::Prune),
            "-quit" => act(self, Action::Quit),
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let mut argv = Vec::new();
                loop {
                    let a = self
                        .args
                        .get(self.i)
                        .cloned()
                        .ok_or_else(|| format!("missing argument to `{name}'"))?;
                    self.i += 1;
                    if a == ";" {
                        break;
                    }
                    if a == "+" && argv.last().is_some_and(|l| l == "{}") {
                        let id = self.batches;
                        self.batches += 1;
                        return act(
                            self,
                            Action::Exec {
                                argv,
                                batch: true,
                                id,
                            },
                        );
                    }
                    argv.push(a);
                }
                if argv.is_empty() {
                    return Err(format!("missing argument to `{name}'"));
                }
                act(
                    self,
                    Action::Exec {
                        argv,
                        batch: false,
                        id: 0,
                    },
                )
            }
            "-maxdepth" | "-mindepth" => {
                let v = self.value(&name)?;
                let n: usize = v.parse().map_err(|_| {
                    format!("Expected a positive decimal integer argument to {name}, but got '{v}'")
                })?;
                if name == "-maxdepth" {
                    self.opts.maxdepth = n;
                } else {
                    self.opts.mindepth = n;
                }
                t(Test::True)
            }
            "-depth" => {
                self.opts.depth_first = true;
                t(Test::True)
            }
            "-xdev"
            | "-mount"
            | "-noleaf"
            | "-ignore_readdir_race"
            | "-noignore_readdir_race"
            | "-daystart" => t(Test::True),
            "-follow" => {
                self.opts.follow = true;
                t(Test::True)
            }
            other if other.starts_with('-') => Err(format!("unknown predicate `{other}'")),
            other => Err(format!("paths must precede expression: `{other}'")),
        }
    }
}

struct Run {
    opts: Opts,
    expr: Expr,
    now: i64,
    batches: Vec<Vec<String>>,
    batch_argv: Vec<Vec<String>>,
    status: i32,
    quit: bool,
}

/// Per-file evaluation result: whether to descend, set by `-prune`.
struct Walk {
    prune: bool,
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let mut i = 0;
    let mut opts = Opts {
        maxdepth: usize::MAX,
        mindepth: 0,
        depth_first: false,
        follow: false,
        follow_cmdline: false,
    };
    while i < args.len() {
        match args[i].as_str() {
            "-L" => opts.follow = true,
            "-H" => opts.follow_cmdline = true,
            "-P" => (opts.follow, opts.follow_cmdline) = (false, false),
            _ => break,
        }
        i += 1;
    }
    let first_expr = args[i..]
        .iter()
        .position(|a| a.starts_with('-') && a.len() > 1 || a == "(" || a == "!")
        .map_or(args.len(), |p| i + p);
    let mut paths: Vec<String> = args[i..first_expr].to_vec();
    if paths.is_empty() {
        paths.push(".".into());
    }
    let now = Time::now().secs;
    let mut p = Parser {
        args: &args[first_expr..],
        i: 0,
        opts,
        batches: 0,
        has_action: false,
        parens: 0,
    };
    let expr = if p.args.is_empty() {
        Expr::Test(Test::True)
    } else {
        match p.or() {
            Ok(e) if p.i >= p.args.len() => e,
            Ok(_) => {
                let left = &p.args[p.i];
                c.error(if left == ")" {
                    "you have too many ')'".to_string()
                } else if left.starts_with('-') {
                    format!("unknown predicate `{left}'")
                } else {
                    format!("paths must precede expression: `{left}'")
                });
                return 1;
            }
            Err(e) => {
                c.error(e);
                return 1;
            }
        }
    };
    let expr = if p.has_action {
        expr
    } else {
        Expr::And(Box::new(expr), Box::new(Expr::Action(Action::Print)))
    };
    let n_batches = p.batches;
    let _ = p.parens;
    let mut r = Run {
        opts: p.opts,
        expr,
        now,
        batches: vec![Vec::new(); n_batches],
        batch_argv: vec![Vec::new(); n_batches],
        status: 0,
        quit: false,
    };
    for path in &paths {
        if r.quit {
            break;
        }
        walk_root(c, &mut r, path);
    }
    flush_batches(c, &mut r);
    r.status
}

fn walk_root(c: &mut Ctx, r: &mut Run, path: &str) {
    let follow = r.opts.follow || r.opts.follow_cmdline;
    let info = match fsx::stat_opt(path, follow).or_else(|e| {
        if follow {
            fsx::lstat(path).map_err(|_| e)
        } else {
            Err(e)
        }
    }) {
        Ok(i) => i,
        Err(e) => {
            c.error(format_args!("'{path}': {}", fsx::err_text(&e)));
            r.status = 1;
            return;
        }
    };
    visit(c, r, path, path.len(), 0, &info);
}

fn visit(c: &mut Ctx, r: &mut Run, path: &str, start_len: usize, depth: usize, info: &Info) {
    if r.quit {
        return;
    }
    let is_dir = info.is_dir();
    let mut pruned = false;
    if !r.opts.depth_first && depth >= r.opts.mindepth {
        pruned = evaluate_at(c, r, path, start_len, depth, info);
    }
    if is_dir && depth < r.opts.maxdepth && !pruned && !r.quit {
        match fs::read_dir(path) {
            Ok(_) => {
                for name in fsx::dir_names_raw(path).unwrap_or_default() {
                    let child = fsx::join_path(path, &name);
                    let ci = match fsx::stat_opt(&child, r.opts.follow) {
                        Ok(i) => i,
                        Err(e) => match fsx::lstat(&child) {
                            Ok(i) => i,
                            Err(_) => {
                                c.error(format_args!("'{child}': {}", fsx::err_text(&e)));
                                r.status = 1;
                                continue;
                            }
                        },
                    };
                    visit(c, r, &child, start_len, depth + 1, &ci);
                    if r.quit {
                        return;
                    }
                }
            }
            Err(e) => {
                c.error(format_args!("'{path}': {}", fsx::err_text(&e)));
                r.status = 1;
            }
        }
    }
    if r.opts.depth_first && depth >= r.opts.mindepth && !r.quit {
        evaluate_at(c, r, path, start_len, depth, info);
    }
}

/// Evaluates the expression for one file; returns whether `-prune` was hit.
fn evaluate_at(
    c: &mut Ctx,
    r: &mut Run,
    path: &str,
    start_len: usize,
    depth: usize,
    info: &Info,
) -> bool {
    let entry = Entry {
        path,
        start_len,
        depth,
        info,
    };
    let mut w = Walk { prune: false };
    // The expression is borrowed from `r` while evaluating; move it out for the call.
    let expr = std::mem::replace(&mut r.expr, Expr::Test(Test::True));
    eval(c, r, &expr, &entry, &mut w);
    r.expr = expr;
    w.prune
}

fn cmp_i64(cmp: Cmp, a: i64, b: i64) -> bool {
    match cmp {
        Cmp::Less => a < b,
        Cmp::Equal => a == b,
        Cmp::Greater => a > b,
    }
}

fn eval(c: &mut Ctx, r: &mut Run, e: &Expr, f: &Entry, w: &mut Walk) -> bool {
    match e {
        Expr::Not(x) => !eval(c, r, x, f, w),
        Expr::And(a, b) => eval(c, r, a, f, w) && eval(c, r, b, f, w),
        Expr::Or(a, b) => eval(c, r, a, f, w) || eval(c, r, b, f, w),
        Expr::Test(t) => test(r, t, f),
        Expr::Action(a) => action(c, r, a, f, w),
    }
}

fn base(path: &str) -> &str {
    let t = path.trim_end_matches(['/', '\\']);
    if t.is_empty() {
        return path;
    }
    fsx::base_name(path)
}

fn test(r: &Run, t: &Test, f: &Entry) -> bool {
    let ci = |case: bool| case || cfg!(windows);
    match t {
        Test::True => true,
        Test::False => false,
        Test::Name(p, case) => glob::matches(p, base(f.path), ci(*case)),
        Test::Path(p, case) => glob::matches(p, f.path, ci(*case)),
        Test::Regex(re) => re.matcher().is_match(f.path.as_bytes()),
        Test::Type(kinds) => kinds.iter().any(|k| type_char(f.info.kind) == *k),
        Test::Size(cmp, n, unit) => cmp_i64(*cmp, f.info.size.div_ceil(*unit) as i64, *n as i64),
        Test::Time {
            field,
            cmp,
            n,
            unit,
        } => {
            let t = match field {
                'a' => f.info.atime,
                'c' => f.info.ctime,
                _ => f.info.mtime,
            };
            cmp_i64(*cmp, (r.now - t.secs).div_euclid(*unit), *n)
        }
        Test::Newer(t) => f.info.mtime > *t,
        Test::Empty => match f.info.kind {
            Kind::File => f.info.size == 0,
            Kind::Dir => fs::read_dir(f.path).is_ok_and(|mut d| d.next().is_none()),
            _ => false,
        },
        Test::Perm(kind, m) => {
            let mode = f.info.mode & 0o7777;
            match kind {
                '-' => mode & m == *m,
                '/' => *m == 0 || mode & m != 0,
                _ => mode == *m,
            }
        }
        Test::Links(cmp, n) => cmp_i64(*cmp, f.info.nlink as i64, *n as i64),
    }
}

fn type_char(k: Kind) -> char {
    match k {
        Kind::File => 'f',
        Kind::Dir => 'd',
        Kind::Symlink => 'l',
        Kind::Fifo => 'p',
        Kind::Socket => 's',
        Kind::BlockDev => 'b',
        Kind::CharDev => 'c',
        Kind::Other => 'f',
    }
}

fn action(c: &mut Ctx, r: &mut Run, a: &Action, f: &Entry, w: &mut Walk) -> bool {
    match a {
        Action::Print => {
            c.out.s(f.path);
            c.out.s("\n");
            true
        }
        Action::Print0 => {
            c.out.s(f.path);
            c.out.bytes(&[0]);
            true
        }
        Action::Printf(fmt) => {
            let s = printf(fmt, f);
            c.out.s(&s);
            true
        }
        Action::Ls => {
            let line = format!(
                "{} {:>4} {} {:>8} {}\n",
                f.info.ino,
                f.info.blocks.div_ceil(2),
                crate::cmds::ls::mode_string(f.info),
                f.info.size,
                f.path
            );
            c.out.s(&line);
            true
        }
        Action::Prune => {
            if !r.opts.depth_first {
                w.prune = true;
            }
            true
        }
        Action::Quit => {
            r.quit = true;
            true
        }
        Action::Delete => {
            if f.depth == 0 && f.path == "." {
                return true;
            }
            let res = if f.info.is_dir() {
                fs::remove_dir(f.path)
            } else {
                fs::remove_file(f.path).or_else(|e| fs::remove_dir(f.path).map_err(|_| e))
            };
            match res {
                Ok(()) => true,
                Err(e) => {
                    c.error(format_args!(
                        "cannot delete '{}': {}",
                        f.path,
                        fsx::err_text(&e)
                    ));
                    r.status = 1;
                    false
                }
            }
        }
        Action::Exec {
            argv, batch: false, ..
        } => {
            let args: Vec<String> = argv[1..].iter().map(|a| a.replace("{}", f.path)).collect();
            let prog = argv[0].replace("{}", f.path);
            c.out.sync();
            match proc::command(&prog, &args)
                .stdin(std::process::Stdio::null())
                .status()
            {
                Ok(s) => s.success(),
                Err(e) => {
                    c.error(format_args!("'{prog}': {}", fsx::err_text(&e)));
                    false
                }
            }
        }
        Action::Exec {
            argv,
            batch: true,
            id,
        } => {
            if r.batch_argv[*id].is_empty() {
                r.batch_argv[*id] = argv.clone();
            }
            r.batches[*id].push(f.path.to_string());
            if r.batches[*id].iter().map(|p| p.len() + 1).sum::<usize>() > MAX_BATCH {
                flush_batch(c, r, *id);
            }
            true
        }
    }
}

/// Command-line budget for one `-exec ... +` invocation.
const MAX_BATCH: usize = if cfg!(windows) { 24_000 } else { 120_000 };

fn flush_batches(c: &mut Ctx, r: &mut Run) {
    for id in 0..r.batches.len() {
        flush_batch(c, r, id);
    }
}

fn flush_batch(c: &mut Ctx, r: &mut Run, id: usize) {
    if r.batches[id].is_empty() {
        return;
    }
    let files = std::mem::take(&mut r.batches[id]);
    let template = &r.batch_argv[id];
    let mut args: Vec<String> = Vec::new();
    for a in &template[1..template.len() - 1] {
        args.push(a.clone());
    }
    args.extend(files);
    c.out.sync();
    match proc::command(&template[0], &args)
        .stdin(std::process::Stdio::null())
        .status()
    {
        Ok(s) if s.success() => {}
        Ok(_) => r.status = 1,
        Err(e) => {
            c.error(format_args!("'{}': {}", template[0], fsx::err_text(&e)));
            r.status = 1;
        }
    }
}

/// `-printf` formats: `%p %f %h %P %s %y %m %d %% ` and the escapes `\n \t \0 \\`.
fn printf(fmt: &str, f: &Entry) -> String {
    let mut out = String::new();
    let mut it = fmt.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '\\' => match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('0') => out.push('\0'),
                Some('\\') => out.push('\\'),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push('\\'),
            },
            '%' => match it.next() {
                Some('p') => out.push_str(f.path),
                Some('f') => out.push_str(base(f.path)),
                Some('h') => out.push_str(&crate::cmds::misc::dir_of(f.path)),
                Some('P') => out.push_str(
                    f.path
                        .get(f.start_len..)
                        .unwrap_or("")
                        .trim_start_matches(['/', '\\']),
                ),
                Some('s') => out.push_str(&f.info.size.to_string()),
                Some('y') => out.push(type_char(f.info.kind)),
                Some('m') => out.push_str(&format!("{:o}", f.info.mode & 0o7777)),
                Some('d') => out.push_str(&f.depth.to_string()),
                Some('%') => out.push('%'),
                Some(o) => {
                    out.push('%');
                    out.push(o);
                }
                None => out.push('%'),
            },
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> PResult<Expr> {
        let v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut p = Parser {
            args: &v,
            i: 0,
            opts: Opts {
                maxdepth: usize::MAX,
                mindepth: 0,
                depth_first: false,
                follow: false,
                follow_cmdline: false,
            },
            batches: 0,
            has_action: false,
            parens: 0,
        };
        let e = p.or()?;
        if p.i < v.len() {
            return Err(format!("leftover {}", v[p.i]));
        }
        Ok(e)
    }

    #[test]
    fn expression_grammar() {
        assert!(parse(&["-name", "*.rs", "-o", "-name", "*.md"]).is_ok());
        assert!(
            parse(&["(", "-type", "f", "-o", "-type", "d", ")", "-a", "!", "-name", "x"]).is_ok()
        );
        assert!(parse(&["-name"]).is_err());
        assert!(parse(&["-bogus"]).is_err());
        assert!(parse(&["(", "-true"]).is_err());
        assert!(parse(&["-true", ")"]).is_err());
        assert!(parse(&["-type", "z"]).is_err());
        assert!(parse(&["-exec", "echo", "{}", ";"]).is_ok());
        assert!(parse(&["-exec", "echo", "{}", "+"]).is_ok());
        assert!(parse(&["-exec", "echo"]).is_err());
    }

    #[test]
    fn sizes_and_modes() {
        assert!(matches!(
            parse_size("+10k").unwrap(),
            Test::Size(Cmp::Greater, 10, 1024)
        ));
        assert!(matches!(
            parse_size("5").unwrap(),
            Test::Size(Cmp::Equal, 5, 512)
        ));
        assert!(matches!(
            parse_size("-2M").unwrap(),
            Test::Size(Cmp::Less, 2, 1_048_576)
        ));
        assert!(parse_size("1x").is_err());
        assert_eq!(parse_mode("-644").unwrap(), ('-', 0o644));
        assert_eq!(parse_mode("/111").unwrap(), ('/', 0o111));
        assert_eq!(parse_mode("755").unwrap(), ('=', 0o755));
        assert!(parse_mode("9").is_err());
    }
}
