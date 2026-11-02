//! `ls`: formats (`-1 -C -x -m -l`), sorting, colours, quoting, `-R`, `-d`, `-a -A`, `-h`, ...
//!
//! On Windows the listing hides entries with the hidden or system attribute (unless `-a`/`-A`),
//! permissions come from the read-only attribute and the extension (see `fsx`), and the owner is
//! the user name. Output is one entry per line when stdout is not a terminal, columns otherwise,
//! like GNU. Names are quoted `shell-escape` style on a terminal.

use crate::collate;
use crate::color::{self, LsColors, Mode};
use crate::ctx::Ctx;
use crate::fsx::{self, join_path as join, Info, Kind, Time};
use crate::glob;
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::time as tm;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::io;

const OPTS: &[Opt] = &[
    flag('a', "all"),
    flag('A', "almost-all"),
    flag('B', "ignore-backups"),
    flag('C', ""),
    flag('F', "classify"),
    flag('G', "no-group"),
    flag('H', "dereference-command-line"),
    val('I', "ignore"),
    flag('L', "dereference"),
    flag('N', "literal"),
    flag('Q', "quote-name"),
    flag('R', "recursive"),
    flag('S', ""),
    flag('U', ""),
    flag('X', ""),
    flag('b', "escape"),
    flag('c', ""),
    flag('d', "directory"),
    flag('f', ""),
    flag('g', ""),
    flag('h', "human-readable"),
    flag('i', "inode"),
    flag('k', "kibibytes"),
    flag('l', ""),
    flag('m', ""),
    flag('n', "numeric-uid-gid"),
    flag('o', ""),
    flag('p', "indicator-style-slash"),
    flag('q', "hide-control-chars"),
    flag('r', "reverse"),
    flag('s', "size"),
    flag('t', ""),
    flag('u', ""),
    flag('v', ""),
    flag('x', ""),
    flag('1', ""),
    val('w', "width"),
    val('T', "tabsize"),
    optval('\u{100}', "color"),
    long('\u{101}', "group-directories-first", Arg::No),
    long('\u{102}', "quoting-style", Arg::Req),
    long('\u{103}', "time-style", Arg::Req),
    long('\u{104}', "full-time", Arg::No),
    long('\u{105}', "si", Arg::No),
    long('\u{106}', "time", Arg::Req),
    long('\u{107}', "hide", Arg::Req),
    long('\u{108}', "file-type", Arg::No),
    long('\u{109}', "sort", Arg::Req),
    long('\u{10a}', "author", Arg::No),
    long('\u{10b}', "format", Arg::Req),
    long('\u{10c}', "indicator-style", Arg::Req),
];

#[derive(Clone, Copy, PartialEq)]
enum Format {
    One,
    Columns,
    Across,
    Commas,
    Long,
}

#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Name,
    Time,
    Size,
    Ext,
    Version,
    None,
}

#[derive(Clone, Copy, PartialEq)]
enum TimeField {
    Mtime,
    Atime,
    Ctime,
    Birth,
}

#[derive(Clone, Copy, PartialEq)]
enum Quote {
    Literal,
    Shell,
    ShellAlways,
    ShellEscape,
    ShellEscapeAlways,
    C,
    Escape,
}

#[derive(Clone, PartialEq)]
enum TimeStyle {
    Default,
    LongIso,
    FullIso,
    Iso,
    Custom(String, Option<String>),
}

struct Opts {
    all: bool,
    almost: bool,
    format: Format,
    sort: SortBy,
    reverse: bool,
    dirs_first: bool,
    recursive: bool,
    dir_itself: bool,
    classify: u8, // 0 none, 1 slash only, 2 full, 3 file-type (no '*')
    inode: bool,
    blocks: bool,
    human: Option<u64>,
    kib: bool,
    numeric: bool,
    no_owner: bool,
    no_group: bool,
    deref_all: bool,
    deref_cmdline: Option<bool>,
    time: TimeField,
    time_style: TimeStyle,
    quote: Quote,
    hide_ctrl: bool,
    ignore_backups: bool,
    ignore: Vec<String>,
    color: bool,
    width: usize,
    tab: usize,
}

impl Opts {
    fn needs_info(&self) -> bool {
        self.format == Format::Long
            || self.color
            || self.classify != 0
            || self.inode
            || self.blocks
            || matches!(self.sort, SortBy::Time | SortBy::Size)
            || cfg!(windows)
    }
}

struct Link {
    target: String,
    /// Info of the target; `None` when it does not exist (orphan).
    info: Option<Info>,
}

struct Entry {
    name: String,
    path: String,
    info: Option<Info>,
    link: Option<Link>,
    /// `-L` could not follow this symlink: long format shows `?` fields.
    broken: bool,
}

impl Entry {
    fn is_dir(&self) -> bool {
        self.info.as_ref().is_some_and(Info::is_dir)
    }

    /// Directory, or symlink to one (for `--group-directories-first`).
    fn dir_like(&self) -> bool {
        self.is_dir()
            || self
                .link
                .as_ref()
                .and_then(|l| l.info.as_ref())
                .is_some_and(Info::is_dir)
    }

    fn time(&self, f: TimeField) -> Time {
        let Some(i) = &self.info else {
            return Time::default();
        };
        match f {
            TimeField::Mtime => i.mtime,
            TimeField::Atime => i.atime,
            TimeField::Ctime => i.ctime,
            TimeField::Birth => i.btime.unwrap_or(i.mtime),
        }
    }
}

fn parse_quote(s: &str) -> Option<Quote> {
    Some(match s {
        "literal" => Quote::Literal,
        "shell" => Quote::Shell,
        "shell-always" => Quote::ShellAlways,
        "shell-escape" => Quote::ShellEscape,
        "shell-escape-always" => Quote::ShellEscapeAlways,
        "c" | "c-maybe" => Quote::C,
        "escape" => Quote::Escape,
        "locale" | "clocale" => Quote::ShellAlways,
        _ => return None,
    })
}

fn build_opts(c: &mut Ctx, p: &opts::Parsed) -> Result<Opts, i32> {
    let tty = color::stdout_is_tty();
    let mut o = Opts {
        all: false,
        almost: false,
        format: if tty { Format::Columns } else { Format::One },
        sort: SortBy::Name,
        reverse: p.has('r'),
        dirs_first: p.has('\u{101}'),
        recursive: p.has('R'),
        dir_itself: p.has('d'),
        classify: 0,
        inode: p.has('i'),
        blocks: p.has('s'),
        human: None,
        kib: p.has('k'),
        numeric: p.has('n'),
        no_owner: false,
        no_group: p.has('G'),
        deref_all: p.has('L'),
        deref_cmdline: None,
        time: TimeField::Mtime,
        time_style: TimeStyle::Default,
        quote: if tty {
            Quote::ShellEscape
        } else {
            Quote::Literal
        },
        hide_ctrl: tty,
        ignore_backups: p.has('B'),
        ignore: p
            .values('I')
            .into_iter()
            .chain(p.values('\u{107}'))
            .map(String::from)
            .collect(),
        color: false,
        width: 80,
        tab: p.value('T').and_then(|t| t.parse().ok()).unwrap_or(8),
    };
    if let Ok(q) = std::env::var("QUOTING_STYLE") {
        if let Some(q) = parse_quote(&q) {
            o.quote = q;
        }
    }
    let mut color_mode = Mode::Never;
    for (id, v) in &p.opts {
        match id {
            'a' => (o.all, o.almost) = (true, false),
            'A' => (o.all, o.almost) = (false, true),
            'f' => {
                (o.all, o.almost, o.sort) = (true, false, SortBy::None);
                color_mode = Mode::Never;
            }
            'l' | 'n' => o.format = Format::Long,
            'g' => (o.format, o.no_owner) = (Format::Long, true),
            'o' => (o.format, o.no_group) = (Format::Long, true),
            '1' => o.format = Format::One,
            'C' => o.format = Format::Columns,
            'x' => o.format = Format::Across,
            'm' => o.format = Format::Commas,
            't' => o.sort = SortBy::Time,
            'S' => o.sort = SortBy::Size,
            'X' => o.sort = SortBy::Ext,
            'U' => o.sort = SortBy::None,
            'v' => o.sort = SortBy::Version,
            'u' => o.time = TimeField::Atime,
            'c' => o.time = TimeField::Ctime,
            'h' => o.human = Some(1024),
            '\u{105}' => o.human = Some(1000),
            'F' => o.classify = 2,
            'p' => o.classify = 1,
            '\u{108}' => o.classify = 3,
            'b' => o.quote = Quote::Escape,
            'Q' => o.quote = Quote::C,
            'N' => o.quote = Quote::Literal,
            'q' => o.hide_ctrl = true,
            'H' => o.deref_cmdline = Some(true),
            '\u{100}' => match color::parse_mode(v.as_deref()) {
                Ok(m) => color_mode = m,
                Err(e) => return Err(c.usage(e, 1)),
            },
            '\u{102}' => match v.as_deref().and_then(parse_quote) {
                Some(q) => o.quote = q,
                None => {
                    return Err(c.usage(
                        format_args!(
                            "invalid argument '{}' for '--quoting-style'",
                            v.as_deref().unwrap_or("")
                        ),
                        2,
                    ))
                }
            },
            '\u{103}' => o.time_style = parse_time_style(v.as_deref().unwrap_or("")),
            '\u{104}' => (o.format, o.time_style) = (Format::Long, TimeStyle::FullIso),
            '\u{106}' => match v.as_deref() {
                Some("atime" | "access" | "use") => o.time = TimeField::Atime,
                Some("ctime" | "status") => o.time = TimeField::Ctime,
                Some("birth" | "creation") => o.time = TimeField::Birth,
                Some("mtime" | "modification") => o.time = TimeField::Mtime,
                other => {
                    return Err(c.usage(
                        format_args!("invalid argument '{}' for '--time'", other.unwrap_or("")),
                        2,
                    ))
                }
            },
            '\u{109}' => match v.as_deref() {
                Some("none") => o.sort = SortBy::None,
                Some("time") => o.sort = SortBy::Time,
                Some("size") => o.sort = SortBy::Size,
                Some("extension") => o.sort = SortBy::Ext,
                Some("version") => o.sort = SortBy::Version,
                Some("name") => o.sort = SortBy::Name,
                other => {
                    return Err(c.usage(
                        format_args!("invalid argument '{}' for '--sort'", other.unwrap_or("")),
                        2,
                    ))
                }
            },
            '\u{10b}' => match v.as_deref() {
                Some("long" | "verbose") => o.format = Format::Long,
                Some("single-column") => o.format = Format::One,
                Some("columns" | "vertical") => o.format = Format::Columns,
                Some("across" | "horizontal") => o.format = Format::Across,
                Some("commas") => o.format = Format::Commas,
                other => {
                    return Err(c.usage(
                        format_args!("invalid argument '{}' for '--format'", other.unwrap_or("")),
                        2,
                    ))
                }
            },
            '\u{10c}' => match v.as_deref() {
                Some("none") => o.classify = 0,
                Some("slash") => o.classify = 1,
                Some("classify") => o.classify = 2,
                Some("file-type") => o.classify = 3,
                other => {
                    return Err(c.usage(
                        format_args!(
                            "invalid argument '{}' for '--indicator-style'",
                            other.unwrap_or("")
                        ),
                        2,
                    ))
                }
            },
            _ => {}
        }
    }
    if o.human.is_some() {
        o.kib = false;
    }
    o.color = color::enabled(color_mode);
    if o.color && p.value('T').is_none() {
        o.tab = 0;
    }
    o.width = terminal_width(p.value('w'));
    Ok(o)
}

fn terminal_width(opt: Option<&str>) -> usize {
    if let Some(w) = opt.and_then(|w| w.parse::<usize>().ok()).filter(|&w| w > 0) {
        return w;
    }
    if let Some(w) = std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&w| w > 0)
    {
        return w;
    }
    crate::sys::term_width().unwrap_or(80)
}

fn parse_time_style(s: &str) -> TimeStyle {
    match s {
        "long-iso" => TimeStyle::LongIso,
        "full-iso" => TimeStyle::FullIso,
        "iso" => TimeStyle::Iso,
        "locale" | "default" => TimeStyle::Default,
        _ => match s.strip_prefix('+') {
            Some(f) => match f.split_once('\n') {
                Some((a, b)) => TimeStyle::Custom(a.to_string(), Some(b.to_string())),
                None => TimeStyle::Custom(f.to_string(), None),
            },
            None => TimeStyle::Default,
        },
    }
}

// ----------------------------------------------------------------------------- name rendering

fn needs_shell_quote(name: &str) -> bool {
    if name.is_empty() {
        return true;
    }
    name.chars().enumerate().any(|(i, ch)| match ch {
        '#' | '~' => i == 0,
        ' ' | '\t' | '\n' | '!' | '"' | '$' | '&' | '\'' | '(' | ')' | '*' | ';' | '<' | '='
        | '>' | '?' | '[' | '\\' | '^' | '`' | '|' => true,
        _ => false,
    })
}

pub fn shell_quote(name: &str, escape: bool, always: bool) -> String {
    let has_ctrl = escape && name.chars().any(char::is_control);
    if !always && !has_ctrl && !needs_shell_quote(name) {
        return name.to_string();
    }
    if has_ctrl {
        return shell_escape_segments(name);
    }
    if name.contains('\'') && !name.contains(['"', '$', '`', '\\']) {
        return format!("\"{name}\"");
    }
    format!("'{}'", name.replace('\'', "'\\''"))
}

/// `'a'$'\n''b'` form for names with control characters.
fn shell_escape_segments(name: &str) -> String {
    let mut out = String::from("'");
    let mut in_quote = true;
    for ch in name.chars() {
        if ch.is_control() {
            if in_quote {
                out.push('\'');
                in_quote = false;
            }
            out.push_str("$'");
            out.push_str(&escape_char(ch));
            out.push('\'');
        } else {
            if !in_quote {
                out.push('\'');
                in_quote = true;
            }
            if ch == '\'' {
                out.push_str("'\\''");
            } else {
                out.push(ch);
            }
        }
    }
    if in_quote {
        out.push('\'');
    }
    out
}

fn escape_char(ch: char) -> String {
    match ch {
        '\n' => "\\n".into(),
        '\t' => "\\t".into(),
        '\r' => "\\r".into(),
        '\x07' => "\\a".into(),
        '\x08' => "\\b".into(),
        '\x0b' => "\\v".into(),
        '\x0c' => "\\f".into(),
        '\x1b' => "\\033".into(),
        c => format!("\\{:03o}", c as u32),
    }
}

fn c_escape(name: &str, quotes: bool, space: bool) -> String {
    let mut s = String::new();
    for ch in name.chars() {
        match ch {
            '"' if quotes => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            ' ' if space => s.push_str("\\ "),
            c if c.is_control() => s.push_str(&escape_char(c)),
            c => s.push(c),
        }
    }
    if quotes {
        format!("\"{s}\"")
    } else {
        s
    }
}

fn quote_name(name: &str, o: &Opts) -> String {
    let n;
    let name = if o.hide_ctrl && matches!(o.quote, Quote::Literal) {
        n = name
            .chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .collect::<String>();
        &n
    } else {
        name
    };
    match o.quote {
        Quote::Literal => name.to_string(),
        Quote::Shell => shell_quote(name, false, false),
        Quote::ShellAlways => shell_quote(name, false, true),
        Quote::ShellEscape => shell_quote(name, true, false),
        Quote::ShellEscapeAlways => shell_quote(name, true, true),
        Quote::C => c_escape(name, true, false),
        Quote::Escape => c_escape(name, false, true),
    }
}

// ----------------------------------------------------------------------------------- colouring

fn is_colored(v: Option<&str>) -> bool {
    v.is_some_and(|s| !s.is_empty() && s != "0" && s != "00")
}

struct Painter {
    palette: LsColors,
    used: bool,
}

impl Painter {
    /// SGR code for an entry, following GNU's precedence rules.
    fn code_for(&self, e: &Entry) -> Option<String> {
        let p = &self.palette;
        let ln_target = p.get("ln") == Some("target");
        let info = match (&e.link, &e.info) {
            (Some(l), Some(i)) if i.is_symlink() => {
                if l.info.is_none() && (ln_target || is_colored(p.get("or"))) {
                    return p.get("or").map(String::from);
                }
                if ln_target {
                    l.info.as_ref().unwrap_or(i)
                } else {
                    return p.get("ln").map(String::from);
                }
            }
            (_, Some(i)) => i,
            _ => return None,
        };
        self.code_for_info(info, &e.name)
    }

    fn code_for_info(&self, i: &Info, name: &str) -> Option<String> {
        let p = &self.palette;
        let key = match i.kind {
            Kind::Dir => {
                let sticky = i.mode & 0o1000 != 0;
                let ow = i.mode & 0o002 != 0;
                if sticky && ow && is_colored(p.get("tw")) {
                    "tw"
                } else if ow && is_colored(p.get("ow")) {
                    "ow"
                } else if sticky && is_colored(p.get("st")) {
                    "st"
                } else {
                    "di"
                }
            }
            Kind::Symlink => "ln",
            Kind::Fifo => "pi",
            Kind::Socket => "so",
            Kind::BlockDev => "bd",
            Kind::CharDev => "cd",
            Kind::File | Kind::Other => {
                if i.mode & 0o4000 != 0 && is_colored(p.get("su")) {
                    "su"
                } else if i.mode & 0o2000 != 0 && is_colored(p.get("sg")) {
                    "sg"
                } else if i.mode & 0o111 != 0 && is_colored(p.get("ex")) {
                    "ex"
                } else if i.nlink > 1 && is_colored(p.get("mh")) {
                    "mh"
                } else {
                    return p.by_name(name).or_else(|| p.get("fi")).map(String::from);
                }
            }
        };
        p.get(key).map(String::from)
    }

    fn paint(&mut self, text: &str, code: Option<String>) -> String {
        let Some(code) = code else {
            return text.to_string();
        };
        let rs = self.palette.get("rs").unwrap_or("0").to_string();
        let first = if self.used {
            String::new()
        } else {
            format!("\x1b[{rs}m")
        };
        self.used = true;
        format!("{first}\x1b[{code}m{text}\x1b[{rs}m")
    }
}

// ----------------------------------------------------------------------------------- the lister

struct Ls<'a> {
    o: Opts,
    c: &'a mut Ctx,
    painter: Option<Painter>,
    /// Stat symlink targets (needed for `ln=target`, orphan colours, `-F` and directory grouping).
    check_link: bool,
    status: i32,
    now: i64,
    users: HashMap<u32, String>,
    groups: HashMap<u32, String>,
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 2),
    };
    let o = match build_opts(c, &p) {
        Ok(o) => o,
        Err(s) => return s,
    };
    let palette = LsColors::from_env();
    let mut o = o;
    if palette.is_empty() {
        o.color = false;
        o.tab = p.value('T').and_then(|t| t.parse().ok()).unwrap_or(8);
    }
    let painter = o.color.then_some(Painter {
        palette,
        used: false,
    });
    let check_link = o.dirs_first
        || o.classify >= 2
        || painter.as_ref().is_some_and(|p| {
            p.palette.get("ln") == Some("target") || is_colored(p.palette.get("or"))
        });
    let mut ls = Ls {
        o,
        c,
        painter,
        check_link,
        status: 0,
        now: Time::now().secs,
        users: HashMap::new(),
        groups: HashMap::new(),
    };
    let mut operands = p.operand_strings();
    let implicit = operands.is_empty();
    if implicit {
        operands.push(".".into());
    }
    ls.run_operands(operands, implicit)
}

impl Ls<'_> {
    fn run_operands(&mut self, operands: Vec<String>, implicit: bool) -> i32 {
        let deref_default =
            !(self.o.dir_itself || self.o.classify == 2 || self.o.format == Format::Long);
        let deref_cmd = self.o.deref_cmdline.unwrap_or(deref_default);
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        for name in &operands {
            match self.make_entry(name, name, true, deref_cmd) {
                Ok(e) => {
                    if e.is_dir() && !self.o.dir_itself {
                        dirs.push(e);
                    } else {
                        files.push(e);
                    }
                }
                Err(e) => {
                    self.c.error(format_args!(
                        "cannot access '{name}': {}",
                        fsx::err_text(&e)
                    ));
                    self.status = 2;
                }
            }
        }
        self.sort(&mut files);
        self.sort(&mut dirs);
        let multiple = operands.len() > 1;
        if !files.is_empty() {
            self.print_entries(&files, false);
        }
        let show_names = multiple || self.o.recursive;
        let mut first = files.is_empty();
        for d in &dirs {
            self.list_dir(&d.path, show_names, &mut first, true);
        }
        let _ = implicit;
        self.status
    }

    /// Builds an entry; `follow_cmd` applies the command-line symlink rule.
    fn make_entry(
        &self,
        name: &str,
        path: &str,
        cmdline: bool,
        follow_cmd: bool,
    ) -> io::Result<Entry> {
        let follow = self.o.deref_all || (cmdline && follow_cmd);
        let mut info = fsx::stat_opt(path, follow);
        if follow && info.is_err() {
            info = fsx::lstat(path);
        }
        let mut info = info?;
        if self.o.inode || self.o.format == Format::Long {
            fsx::fill_ids(&mut info, path);
        }
        Ok(self.finish_entry(name, path, info))
    }

    fn finish_entry(&self, name: &str, path: &str, info: Info) -> Entry {
        let mut link = None;
        if info.is_symlink() {
            if let Ok(t) = std::fs::read_link(path) {
                let target = fsx::strip_verbatim(t.to_string_lossy().into_owned());
                let info = if self.check_link {
                    fsx::stat(path).ok()
                } else {
                    None
                };
                link = Some(Link { target, info });
            }
        }
        Entry {
            name: name.to_string(),
            path: path.to_string(),
            info: Some(info),
            link,
            broken: false,
        }
    }

    fn sort(&self, v: &mut [Entry]) {
        let o = &self.o;
        if o.sort == SortBy::None && !o.dirs_first {
            if o.reverse {
                v.reverse();
            }
            return;
        }
        v.sort_by(|a, b| {
            if o.dirs_first && a.dir_like() != b.dir_like() {
                return if a.dir_like() {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            let ord = match o.sort {
                SortBy::None => Ordering::Equal,
                SortBy::Name => collate::cmp(&a.name, &b.name),
                SortBy::Time => b
                    .time(o.time)
                    .cmp(&a.time(o.time))
                    .then_with(|| collate::cmp(&a.name, &b.name)),
                SortBy::Size => {
                    let sz = |e: &Entry| e.info.as_ref().map_or(0, |i| i.size);
                    sz(b)
                        .cmp(&sz(a))
                        .then_with(|| collate::cmp(&a.name, &b.name))
                }
                SortBy::Ext => ext_of(&a.name)
                    .cmp(ext_of(&b.name))
                    .then_with(|| collate::cmp(&a.name, &b.name)),
                SortBy::Version => {
                    version_cmp(&a.name, &b.name).then_with(|| collate::cmp(&a.name, &b.name))
                }
            };
            if o.reverse {
                ord.reverse()
            } else {
                ord
            }
        });
    }

    fn list_dir(&mut self, dir: &str, show_name: bool, first: &mut bool, cmdline: bool) {
        if !*first {
            self.c.out.s("\n");
        }
        *first = false;
        if show_name {
            let q = quote_name(dir, &self.o);
            self.c.out.s(&format!("{q}:\n"));
        }
        let mut entries = match self.read_entries(dir) {
            Ok(v) => v,
            Err(e) => {
                self.c.error(format_args!(
                    "cannot open directory '{dir}': {}",
                    fsx::err_text(&e)
                ));
                self.status = self.status.max(if cmdline { 2 } else { 1 });
                return;
            }
        };
        self.sort(&mut entries);
        if self.o.format == Format::Long || self.o.blocks {
            let total = self.total_blocks(&entries);
            self.c.out.s(&format!("total {total}\n"));
        }
        self.print_entries(&entries, true);
        if self.o.recursive {
            for e in entries
                .iter()
                .filter(|e| e.is_dir() && e.name != "." && e.name != "..")
            {
                let child = e.path.clone();
                self.list_dir(&child, true, first, false);
            }
        }
    }

    fn read_entries(&mut self, dir: &str) -> io::Result<Vec<Entry>> {
        let rd = std::fs::read_dir(dir)?;
        let mut out = Vec::new();
        if self.o.all {
            for special in [".", ".."] {
                if let Ok(i) = fsx::stat(&join(dir, special)) {
                    out.push(self.finish_entry(special, &join(dir, special), i));
                }
            }
        }
        let need_info = self.o.needs_info();
        for e in rd {
            let e = match e {
                Ok(e) => e,
                Err(err) => {
                    self.c.error(format_args!(
                        "reading directory '{dir}': {}",
                        fsx::err_text(&err)
                    ));
                    self.status = self.status.max(1);
                    continue;
                }
            };
            let name = e.file_name().to_string_lossy().into_owned();
            if self.hidden_by_name(&name) {
                continue;
            }
            let path = join(dir, &name);
            let info = if need_info || self.o.recursive || self.o.dirs_first {
                let (m, broken) = if self.o.deref_all {
                    match std::fs::metadata(&path) {
                        Ok(m) => (Ok(m), false),
                        Err(err) => {
                            self.c.error(format_args!(
                                "cannot access '{path}': {}",
                                fsx::err_text(&err)
                            ));
                            self.status = self.status.max(1);
                            (e.metadata(), true)
                        }
                    }
                } else {
                    (e.metadata(), false)
                };
                match m {
                    Ok(m) => {
                        let mut i = fsx::info_of(&m, &path);
                        if self.o.inode || self.o.format == Format::Long {
                            fsx::fill_ids(&mut i, &path);
                        }
                        Some((i, broken))
                    }
                    Err(err) => {
                        self.c.error(format_args!(
                            "cannot access '{path}': {}",
                            fsx::err_text(&err)
                        ));
                        self.status = self.status.max(1);
                        continue;
                    }
                }
            } else {
                None
            };
            if let Some((i, _)) = &info {
                if i.hidden && !self.o.all && !self.o.almost {
                    continue;
                }
            }
            out.push(match info {
                Some((i, broken)) => {
                    let mut entry = self.finish_entry(&name, &path, i);
                    entry.broken = broken;
                    entry
                }
                None => Entry {
                    name,
                    path,
                    info: None,
                    link: None,
                    broken: false,
                },
            });
        }
        Ok(out)
    }

    fn hidden_by_name(&self, name: &str) -> bool {
        let o = &self.o;
        if name.starts_with('.') && !o.all && !o.almost {
            return true;
        }
        (o.ignore_backups && name.ends_with('~'))
            || o.ignore.iter().any(|p| glob::matches(p, name, false))
    }

    fn total_blocks(&self, entries: &[Entry]) -> String {
        let sum: u64 = entries
            .iter()
            .filter_map(|e| e.info.as_ref())
            .map(|i| i.blocks)
            .sum();
        match self.o.human {
            Some(base) => human(sum * 512, base),
            None => ((sum * 512).div_ceil(1024)).to_string(),
        }
    }

    // ---- printing

    fn print_entries(&mut self, entries: &[Entry], _in_dir: bool) {
        if entries.is_empty() {
            return;
        }
        match self.o.format {
            Format::Long => self.print_long(entries),
            Format::One => self.print_one(entries),
            Format::Columns | Format::Across => self.print_columns(entries),
            Format::Commas => self.print_commas(entries),
        }
    }

    fn indicator(&self, e: &Entry) -> &'static str {
        let o = &self.o;
        let Some(i) = &e.info else {
            return "";
        };
        if o.classify == 0 {
            return "";
        }
        match i.kind {
            Kind::Dir => "/",
            _ if o.classify == 1 => "",
            Kind::Symlink if o.classify != 3 || true => "@",
            Kind::Fifo => "|",
            Kind::Socket => "=",
            Kind::File if i.is_exec() && o.classify == 2 => "*",
            _ => "",
        }
    }

    /// Quoted name, without colour, with the classification suffix.
    fn plain_name(&self, e: &Entry) -> String {
        format!("{}{}", quote_name(&e.name, &self.o), self.indicator(e))
    }

    /// Name as printed: quoted, coloured; the suffix stays uncoloured.
    fn shown_name(&mut self, e: &Entry) -> String {
        let q = quote_name(&e.name, &self.o);
        let ind = self.indicator(e);
        let colored = match self.painter.as_mut() {
            Some(p) => {
                let code = p.code_for(e);
                p.paint(&q, code)
            }
            None => q,
        };
        format!("{colored}{ind}")
    }

    /// True when some quoted name starts with a quote (the unquoted ones get a leading space).
    fn align_quotes(&self, entries: &[Entry]) -> bool {
        matches!(self.o.quote, Quote::Shell | Quote::ShellEscape)
            && entries
                .iter()
                .any(|e| quote_name(&e.name, &self.o).starts_with(['\'', '"']))
    }

    fn print_one(&mut self, entries: &[Entry]) {
        let (iw, bw) = self.prefix_widths(entries);
        for e in entries {
            let mut line = self.prefix(e, iw, bw);
            line.push_str(&self.shown_name(e));
            line.push('\n');
            self.c.out.s(&line);
        }
    }

    fn prefix_widths(&self, entries: &[Entry]) -> (usize, usize) {
        let iw = if self.o.inode {
            entries
                .iter()
                .filter_map(|e| e.info.as_ref())
                .map(|i| i.ino.to_string().len())
                .max()
                .unwrap_or(1)
        } else {
            0
        };
        let bw = if self.o.blocks {
            entries
                .iter()
                .map(|e| self.block_text(e).len())
                .max()
                .unwrap_or(1)
        } else {
            0
        };
        (iw, bw)
    }

    fn block_text(&self, e: &Entry) -> String {
        let b = e.info.as_ref().map_or(0, |i| i.blocks);
        match self.o.human {
            Some(base) => human(b * 512, base),
            None => (b * 512).div_ceil(1024).to_string(),
        }
    }

    /// `inode blocks ` prefix for `-i`/`-s`.
    fn prefix(&self, e: &Entry, iw: usize, bw: usize) -> String {
        let mut s = String::new();
        if self.o.inode {
            s.push_str(&format!("{:>iw$} ", e.info.as_ref().map_or(0, |i| i.ino)));
        }
        if self.o.blocks {
            s.push_str(&format!("{:>bw$} ", self.block_text(e)));
        }
        s
    }

    fn print_columns(&mut self, entries: &[Entry]) {
        let (iw, bw) = self.prefix_widths(entries);
        let align = self.align_quotes(entries);
        let across = self.o.format == Format::Across;
        // (prefix + alignment pad, display width) per entry; the names are coloured at print time
        // so the first escape sequence appears in print order, like GNU.
        let cells: Vec<(String, usize)> = entries
            .iter()
            .map(|e| {
                let pre = self.prefix(e, iw, bw);
                let pad = if align && !quote_name(&e.name, &self.o).starts_with(['\'', '"']) {
                    " "
                } else {
                    ""
                };
                let len = name_width(&pre) + pad.len() + name_width(&self.plain_name(e));
                (format!("{pre}{pad}"), len)
            })
            .collect();
        let n = cells.len();
        let width = self.o.width;
        let max_cols = (width / 3).clamp(1, n.max(1)).min(n.max(1));
        let (mut best_cols, mut best_arr) = (1usize, vec![0usize]);
        for cols in (1..=max_cols).rev() {
            let rows = n.div_ceil(cols);
            let mut arr = vec![3usize; cols];
            for (i, (_, len)) in cells.iter().enumerate() {
                let idx = if across { i % cols } else { i / rows };
                let real = len + if idx == cols - 1 { 0 } else { 2 };
                arr[idx] = arr[idx].max(real);
            }
            if arr.iter().sum::<usize>() < width || cols == 1 {
                best_cols = cols;
                best_arr = arr;
                break;
            }
        }
        let cols = best_cols;
        let rows = n.div_ceil(cols);
        let starts: Vec<usize> = best_arr
            .iter()
            .scan(0, |acc, w| {
                let s = *acc;
                *acc += w;
                Some(s)
            })
            .collect();
        let mut out = String::new();
        for r in 0..rows {
            let mut pos = 0;
            for (col, &start) in starts.iter().enumerate().take(cols) {
                let i = if across {
                    r * cols + col
                } else {
                    col * rows + r
                };
                if i >= n {
                    break;
                }
                indent(&mut out, pos, start, self.o.tab);
                out.push_str(&cells[i].0);
                out.push_str(&self.shown_name(&entries[i]));
                pos = start + cells[i].1;
            }
            out.push('\n');
        }
        self.c.out.s(&out);
    }

    fn print_commas(&mut self, entries: &[Entry]) {
        let (iw, bw) = self.prefix_widths(entries);
        let width = self.o.width;
        let mut out = String::new();
        let mut pos = 0;
        for (i, e) in entries.iter().enumerate() {
            let pre = self.prefix(e, iw, bw);
            let len = name_width(&pre) + name_width(&self.plain_name(e));
            if i > 0 {
                if width != 0 && pos + len + 2 >= width {
                    out.push_str(",\n");
                    pos = 0;
                } else {
                    out.push_str(", ");
                    pos += 2;
                }
            }
            out.push_str(&pre);
            out.push_str(&self.shown_name(e));
            pos += len;
        }
        out.push('\n');
        self.c.out.s(&out);
    }

    fn owner_name(&mut self, uid: u32) -> String {
        if self.o.numeric {
            return uid.to_string();
        }
        self.users
            .entry(uid)
            .or_insert_with(|| fsx::user_name(uid))
            .clone()
    }

    fn group_name(&mut self, gid: u32) -> String {
        if self.o.numeric {
            return gid.to_string();
        }
        self.groups
            .entry(gid)
            .or_insert_with(|| fsx::group_name(gid))
            .clone()
    }

    fn size_text(&self, i: &Info) -> String {
        if matches!(i.kind, Kind::BlockDev | Kind::CharDev) {
            // Linux dev_t encoding.
            let major = ((i.rdev >> 8) & 0xfff) | ((i.rdev >> 32) & !0xfff);
            let minor = (i.rdev & 0xff) | ((i.rdev >> 12) & !0xff);
            return format!("{major}, {minor}");
        }
        match self.o.human {
            Some(base) => human(i.size, base),
            None if self.o.kib => i.size.to_string(),
            None => i.size.to_string(),
        }
    }

    fn print_long(&mut self, entries: &[Entry]) {
        struct Row {
            pre: [String; 2],
            mode: String,
            nlink: String,
            owner: String,
            group: String,
            size: String,
            date: String,
            name: String,
        }
        let align = self.align_quotes(entries);
        let mut rows = Vec::with_capacity(entries.len());
        for e in entries {
            let Some(i) = e.info.clone() else {
                continue;
            };
            let owner = self.owner_name(i.uid);
            let group = self.group_name(i.gid);
            let mut name = String::new();
            if align && !quote_name(&e.name, &self.o).starts_with(['\'', '"']) {
                name.push(' ');
            }
            name.push_str(&self.shown_name(e));
            if let Some(l) = &e.link {
                if i.is_symlink() && !e.broken {
                    name.push_str(" -> ");
                    name.push_str(&self.link_target_text(l));
                }
            }
            let missing = |s: &str| {
                if e.broken {
                    "?".to_string()
                } else {
                    s.to_string()
                }
            };
            rows.push(Row {
                pre: [
                    if self.o.inode {
                        i.ino.to_string()
                    } else {
                        String::new()
                    },
                    if self.o.blocks {
                        self.block_text(e)
                    } else {
                        String::new()
                    },
                ],
                mode: if e.broken {
                    "l?????????".to_string()
                } else {
                    mode_string(&i)
                },
                nlink: missing(&i.nlink.to_string()),
                owner: missing(&owner),
                group: missing(&group),
                size: missing(&self.size_text(&i)),
                date: missing(&self.format_time(e.time(self.o.time))),
                name,
            });
        }
        let w = |f: &dyn Fn(&Row) -> usize| rows.iter().map(f).max().unwrap_or(0);
        let (w_ino, w_blk) = (w(&|r| r.pre[0].len()), w(&|r| r.pre[1].len()));
        let (w_nl, w_ow, w_gr, w_sz) = (
            w(&|r| r.nlink.len()),
            w(&|r| name_width(&r.owner)),
            w(&|r| name_width(&r.group)),
            w(&|r| r.size.len()),
        );
        let w_dt = w(&|r| r.date.len());
        let mut out = String::new();
        for r in &rows {
            if self.o.inode {
                out.push_str(&format!("{:>w_ino$} ", r.pre[0]));
            }
            if self.o.blocks {
                out.push_str(&format!("{:>w_blk$} ", r.pre[1]));
            }
            out.push_str(&r.mode);
            out.push_str(&format!(" {:>w_nl$}", r.nlink));
            if !self.o.no_owner {
                out.push_str(&format!(" {:<w_ow$}", r.owner));
            }
            if !self.o.no_group {
                out.push_str(&format!(" {:<w_gr$}", r.group));
            }
            out.push_str(&format!(
                " {:>w_sz$} {:>w_dt$} {}\n",
                r.size, r.date, r.name
            ));
        }
        self.c.out.s(&out);
    }

    fn link_target_text(&mut self, l: &Link) -> String {
        let q = quote_name(&l.target, &self.o);
        let Some(p) = self.painter.as_mut() else {
            return q;
        };
        let code = match &l.info {
            Some(i) => p.code_for_info(i, &l.target),
            None => p
                .palette
                .get("mi")
                .filter(|v| is_colored(Some(v)))
                .map(String::from),
        };
        p.paint(&q, code)
    }

    fn format_time(&self, t: Time) -> String {
        let local = tm::local(t.secs);
        let recent = t.secs <= self.now && t.secs >= self.now - 15_778_476;
        let fmt: &str = match &self.o.time_style {
            TimeStyle::LongIso => "%Y-%m-%d %H:%M",
            TimeStyle::FullIso => "%Y-%m-%d %H:%M:%S.%N %z",
            TimeStyle::Iso if recent => "%m-%d %H:%M",
            TimeStyle::Iso => "%Y-%m-%d ",
            TimeStyle::Custom(a, b) => {
                if recent {
                    b.as_deref().unwrap_or(a)
                } else {
                    a
                }
            }
            TimeStyle::Default if recent => "%b %e %H:%M",
            TimeStyle::Default => "%b %e  %Y",
        };
        tm::format(fmt, &local, t.nanos)
    }
}

/// Pads from column `from` to column `to`, with tabs where a tab stop is crossed (like GNU).
fn indent(out: &mut String, mut from: usize, to: usize, tab: usize) {
    while from < to {
        if tab != 0 && to / tab > (from + 1) / tab {
            out.push('\t');
            from += tab - from % tab;
        } else {
            out.push(' ');
            from += 1;
        }
    }
}

/// Columns a name takes in a listing.
fn name_width(s: &str) -> usize {
    fsx::display_width(s)
}

/// `-rwxr-xr-x` style string.
pub fn mode_string(i: &Info) -> String {
    let t = match i.kind {
        Kind::File | Kind::Other => '-',
        Kind::Dir => 'd',
        Kind::Symlink => 'l',
        Kind::Fifo => 'p',
        Kind::Socket => 's',
        Kind::BlockDev => 'b',
        Kind::CharDev => 'c',
    };
    let m = i.mode;
    let bit = |mask: u32, ch: char| if m & mask != 0 { ch } else { '-' };
    let x =
        |mask: u32, special: u32, lower: char, upper: char| match (m & mask != 0, m & special != 0)
        {
            (true, true) => lower,
            (false, true) => upper,
            (true, false) => 'x',
            (false, false) => '-',
        };
    let mut s = String::with_capacity(10);
    s.push(t);
    s.push(bit(0o400, 'r'));
    s.push(bit(0o200, 'w'));
    s.push(x(0o100, 0o4000, 's', 'S'));
    s.push(bit(0o040, 'r'));
    s.push(bit(0o020, 'w'));
    s.push(x(0o010, 0o2000, 's', 'S'));
    s.push(bit(0o004, 'r'));
    s.push(bit(0o002, 'w'));
    s.push(x(0o001, 0o1000, 't', 'T'));
    s
}

/// Human-readable size, rounding up like GNU (`1.5K`, `10K`, `1.0M`).
pub fn human(n: u64, base: u64) -> String {
    if n < base {
        return n.to_string();
    }
    let suffixes: &[&str] = if base == 1000 {
        &["k", "M", "G", "T", "P", "E"]
    } else {
        &["K", "M", "G", "T", "P", "E"]
    };
    let mut d = base as u128;
    for (k, suf) in suffixes.iter().enumerate() {
        let n128 = n as u128;
        let last = k + 1 == suffixes.len();
        if n128 < d * base as u128 || last {
            let tenths = (n128 * 10).div_ceil(d);
            if tenths < 100 {
                return format!("{}.{}{suf}", tenths / 10, tenths % 10);
            }
            let whole = n128.div_ceil(d);
            if whole < base as u128 || last {
                return format!("{whole}{suf}");
            }
        }
        d *= base as u128;
    }
    n.to_string()
}

fn ext_of(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[i..],
        _ => "",
    }
}

/// GNU `filevercmp` (the core of it): digit runs compare as numbers, letters sort before other
/// characters, `~` sorts before everything.
pub fn version_cmp(a: &str, b: &str) -> Ordering {
    fn order(c: u8) -> i32 {
        if c.is_ascii_digit() {
            0
        } else if c.is_ascii_alphabetic() {
            c as i32
        } else if c == b'~' {
            -1
        } else {
            c as i32 + 256
        }
    }
    let (s1, s2) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < s1.len() || j < s2.len() {
        while (i < s1.len() && !s1[i].is_ascii_digit()) || (j < s2.len() && !s2[j].is_ascii_digit())
        {
            let c1 = s1.get(i).map_or(0, |&c| order(c));
            let c2 = s2.get(j).map_or(0, |&c| order(c));
            if c1 != c2 {
                return c1.cmp(&c2);
            }
            i += 1;
            j += 1;
        }
        while s1.get(i) == Some(&b'0') {
            i += 1;
        }
        while s2.get(j) == Some(&b'0') {
            j += 1;
        }
        let mut first_diff = 0i32;
        while i < s1.len() && j < s2.len() && s1[i].is_ascii_digit() && s2[j].is_ascii_digit() {
            if first_diff == 0 {
                first_diff = s1[i] as i32 - s2[j] as i32;
            }
            i += 1;
            j += 1;
        }
        if i < s1.len() && s1[i].is_ascii_digit() {
            return Ordering::Greater;
        }
        if j < s2.len() && s2[j].is_ascii_digit() {
            return Ordering::Less;
        }
        if first_diff != 0 {
            return first_diff.cmp(&0);
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_sizes() {
        assert_eq!(human(0, 1024), "0");
        assert_eq!(human(1023, 1024), "1023");
        assert_eq!(human(1024, 1024), "1.0K");
        assert_eq!(human(1025, 1024), "1.1K");
        assert_eq!(human(10240, 1024), "10K");
        assert_eq!(human(10241, 1024), "11K");
        assert_eq!(human(1_048_575, 1024), "1.0M");
        assert_eq!(human(1500, 1000), "1.5k");
    }

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("plain", true, false), "plain");
        assert_eq!(shell_quote("a b", true, false), "'a b'");
        assert_eq!(shell_quote("it's", true, false), "\"it's\"");
        assert_eq!(shell_quote("it's \"x\"", true, false), "'it'\\''s \"x\"'");
        assert_eq!(shell_quote("a\nb", true, false), "'a'$'\\n''b'");
        assert_eq!(shell_quote("a=b", true, false), "'a=b'");
        assert_eq!(shell_quote("a#b", true, false), "a#b");
        assert_eq!(shell_quote("#a", true, false), "'#a'");
        assert_eq!(c_escape("a\"b", true, false), "\"a\\\"b\"");
        assert_eq!(c_escape("a b", false, true), "a\\ b");
    }

    #[test]
    fn modes() {
        let mut i = Info {
            kind: Kind::File,
            size: 0,
            mode: 0o4755,
            nlink: 1,
            uid: 0,
            gid: 0,
            ino: 0,
            dev: 0,
            blocks: 0,
            mtime: Time::default(),
            atime: Time::default(),
            ctime: Time::default(),
            btime: None,
            hidden: false,
            rdev: 0,
        };
        assert_eq!(mode_string(&i), "-rwsr-xr-x");
        i.mode = 0o1777;
        i.kind = Kind::Dir;
        assert_eq!(mode_string(&i), "drwxrwxrwt");
    }

    #[test]
    fn version_order() {
        assert_eq!(version_cmp("a2", "a10"), Ordering::Less);
        assert_eq!(version_cmp("a02", "a2"), Ordering::Equal);
        assert_eq!(version_cmp("b", "a10"), Ordering::Greater);
        assert_eq!(version_cmp("a", " 7"), Ordering::Less);
        assert_eq!(version_cmp("a~", "a"), Ordering::Less);
    }

    #[test]
    fn extensions() {
        assert_eq!(ext_of("a.tar.gz"), ".gz");
        assert_eq!(ext_of(".bashrc"), "");
        assert_eq!(ext_of("noext"), "");
    }
}
