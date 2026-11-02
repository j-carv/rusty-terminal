//! `du` and `df`.
//!
//! `du` reports disk usage in 1024-byte blocks by default (`blocks * 512` on Unix; the size
//! rounded up to 4 KiB clusters on Windows), counts each hard-linked file once and prints
//! directories after their contents. `df` reads `/proc/self/mounts` on Linux and lists the
//! drives (`C:`) on Windows.

use super::ls::human;
use crate::ctx::Ctx;
use crate::fsx::{self, Info};
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use std::collections::HashSet;

const DU_SPEC: &[Opt] = &[
    flag('a', "all"),
    flag('s', "summarize"),
    flag('h', "human-readable"),
    flag('k', ""),
    flag('m', ""),
    flag('b', "bytes"),
    flag('c', "total"),
    val('d', "max-depth"),
    flag('L', "dereference"),
    flag('x', "one-file-system"),
    flag('0', "null"),
    flag('S', "separate-dirs"),
    val('B', "block-size"),
    long('\u{100}', "apparent-size", Arg::No),
    long('\u{101}', "si", Arg::No),
];

#[derive(Clone, Copy)]
enum Unit {
    Block(u64),
    Human(u64),
}

fn parse_block_size(s: &str) -> Option<u64> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let n: u64 = if digits == 0 {
        1
    } else {
        s[..digits].parse().ok()?
    };
    let mult = match &s[digits..] {
        "" => 1,
        "K" | "KiB" => 1024,
        "M" | "MiB" => 1 << 20,
        "G" | "GiB" => 1 << 30,
        "kB" => 1000,
        "MB" => 1_000_000,
        "GB" => 1_000_000_000,
        _ => return None,
    };
    Some(n * mult)
}

struct Du {
    all: bool,
    summarize: bool,
    unit: Unit,
    apparent: bool,
    max_depth: Option<usize>,
    follow: bool,
    same_dev: bool,
    end: &'static str,
    separate: bool,
    seen: HashSet<(u64, u64)>,
    status: i32,
}

fn usage_of(i: &Info, apparent: bool) -> u64 {
    if apparent {
        // The size of a directory itself is not part of its apparent size.
        if i.is_dir() {
            0
        } else {
            i.size
        }
    } else {
        i.blocks * 512
    }
}

impl Du {
    fn show(&self, bytes: u64) -> String {
        match self.unit {
            Unit::Block(b) => bytes.div_ceil(b).to_string(),
            Unit::Human(base) => human(bytes, base),
        }
    }

    fn print(&self, c: &mut Ctx, bytes: u64, path: &str) {
        let line = format!("{}\t{path}{}", self.show(bytes), self.end);
        c.out.s(&line);
    }

    /// Returns the usage of `path` including everything below it.
    fn visit(
        &mut self,
        c: &mut Ctx,
        path: &str,
        depth: usize,
        root_dev: Option<u64>,
    ) -> (u64, bool) {
        let info = match fsx::stat_opt(path, self.follow) {
            Ok(i) => i,
            Err(e) => {
                c.error(format_args!(
                    "cannot access '{path}': {}",
                    fsx::err_text(&e)
                ));
                self.status = 1;
                return (0, false);
            }
        };
        let own = usage_of(&info, self.apparent);
        let mut dev = root_dev;
        if depth == 0 {
            dev = Some(info.dev);
        }
        if !info.is_dir() && info.nlink > 1 && !self.seen.insert((info.dev, info.ino)) {
            // A hard link already counted: neither added nor listed again.
            return (0, false);
        }
        if !info.is_dir() {
            if depth == 0
                || (self.all && !self.summarize && self.max_depth.is_none_or(|m| depth <= m))
            {
                self.print(c, own, path);
            }
            return (own, false);
        }
        let mut total = own;
        match fsx::dir_names_raw(path) {
            Ok(names) => {
                for n in names {
                    let child = fsx::join_path(path, &n);
                    if self.same_dev {
                        if let (Ok(ci), Some(d)) = (fsx::lstat(&child), dev) {
                            if ci.dev != d {
                                continue;
                            }
                        }
                    }
                    let (t, was_dir) = self.visit(c, &child, depth + 1, dev);
                    // `-S` keeps the size of subdirectories out of their parent.
                    if !(self.separate && was_dir) {
                        total += t;
                    }
                }
            }
            Err(e) => {
                c.error(format_args!(
                    "cannot read directory '{path}': {}",
                    fsx::err_text(&e)
                ));
                self.status = 1;
            }
        }
        if depth == 0 || (!self.summarize && self.max_depth.is_none_or(|m| depth <= m)) {
            self.print(c, total, path);
        }
        (total, true)
    }
}

pub fn du(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(DU_SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut unit = Unit::Block(1024);
    let mut apparent = p.has('\u{100}');
    for (id, v) in &p.opts {
        match id {
            'h' => unit = Unit::Human(1024),
            '\u{101}' => unit = Unit::Human(1000),
            'k' => unit = Unit::Block(1024),
            'm' => unit = Unit::Block(1 << 20),
            'b' => {
                unit = Unit::Block(1);
                apparent = true;
            }
            'B' => match v.as_deref().and_then(parse_block_size) {
                Some(b) => unit = Unit::Block(b),
                None => {
                    return c.usage(
                        format_args!(
                            "invalid suffix in -B argument '{}'",
                            v.as_deref().unwrap_or("")
                        ),
                        1,
                    )
                }
            },
            _ => {}
        }
    }
    let max_depth = match p.value('d') {
        Some(v) => match v.parse::<usize>() {
            Ok(n) => Some(n),
            Err(_) => return c.usage(format_args!("invalid maximum depth '{v}'"), 1),
        },
        None => None,
    };
    if p.has('s') && max_depth.is_some_and(|d| d > 0) {
        return c.usage("warning: summarizing conflicts with --max-depth", 1);
    }
    let mut du = Du {
        all: p.has('a'),
        summarize: p.has('s'),
        unit,
        apparent,
        max_depth,
        follow: p.has('L'),
        same_dev: p.has('x'),
        end: if p.has('0') { "\0" } else { "\n" },
        separate: p.has('S'),
        seen: HashSet::new(),
        status: 0,
    };
    let mut files = p.operand_strings();
    if files.is_empty() {
        files.push(".".into());
    }
    let mut grand = 0;
    for f in &files {
        grand += du.visit(c, f, 0, None).0;
    }
    if p.has('c') {
        du.print(c, grand, "total");
    }
    du.status
}

// ------------------------------------------------------------------------------------------ df

const DF_SPEC: &[Opt] = &[
    flag('h', "human-readable"),
    flag('H', "si"),
    flag('k', ""),
    flag('P', "portability"),
    flag('T', "print-type"),
    flag('a', "all"),
    long('\u{100}', "total", Arg::No),
    optval('B', "block-size"),
];

struct FsRow {
    source: String,
    kind: String,
    total: u64,
    free: u64,
    avail: u64,
    mount: String,
}

#[cfg(target_os = "linux")]
fn system_filesystems(all: bool) -> Vec<FsRow> {
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let unescape = |s: &str| {
        s.replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\012", "\n")
            .replace("\\134", "\\")
    };
    let mut rows: Vec<FsRow> = Vec::new();
    for l in text.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        if f.len() < 3 {
            continue;
        }
        let (source, mount, kind) = (unescape(f[0]), unescape(f[1]), f[2].to_string());
        let Ok((total, free, avail)) = crate::sys::disk_space(&mount) else {
            continue;
        };
        if total == 0 && !all {
            continue;
        }
        if !all
            && rows
                .iter()
                .any(|r| r.source == source && source.starts_with('/'))
        {
            rows.retain(|r| r.source != source);
        }
        rows.push(FsRow {
            source,
            kind,
            total,
            free,
            avail,
            mount,
        });
    }
    rows
}

#[cfg(windows)]
fn system_filesystems(_all: bool) -> Vec<FsRow> {
    crate::sys::drive_roots()
        .into_iter()
        .filter_map(|root| {
            let (total, free, avail) = crate::sys::disk_space(&root).ok()?;
            Some(FsRow {
                source: root.trim_end_matches('\\').to_string(),
                kind: "-".into(),
                total,
                free,
                avail,
                mount: root,
            })
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn system_filesystems(_all: bool) -> Vec<FsRow> {
    Vec::new()
}

/// The row of the file system that holds `path`.
fn row_for(path: &str, rows: &[FsRow]) -> Option<usize> {
    #[cfg(windows)]
    {
        let abs = fsx::strip_verbatim(
            std::fs::canonicalize(path)
                .ok()?
                .to_string_lossy()
                .into_owned(),
        );
        let drive = abs.get(..2)?.to_ascii_uppercase();
        rows.iter()
            .position(|r| r.source.to_ascii_uppercase() == drive)
    }
    #[cfg(not(windows))]
    {
        let abs = std::fs::canonicalize(path).ok()?;
        let mut best: Option<(usize, usize)> = None;
        for (i, r) in rows.iter().enumerate() {
            if abs.starts_with(&r.mount) {
                let len = r.mount.len();
                if best.is_none_or(|(_, l)| len >= l) {
                    best = Some((i, len));
                }
            }
        }
        best.map(|(i, _)| i)
    }
}

pub fn df(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(DF_SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let posix = p.has('P');
    let human_base = if p.has('h') {
        Some(1024)
    } else if p.has('H') {
        Some(1000)
    } else {
        None
    };
    let block = match p.value('B') {
        Some(b) => match parse_block_size(b) {
            Some(v) => v,
            None => return c.usage(format_args!("invalid suffix in -B argument '{b}'"), 1),
        },
        None => 1024,
    };
    let rows = system_filesystems(p.has('a'));
    let operands = p.operand_strings();
    let mut chosen: Vec<&FsRow> = Vec::new();
    let mut status = 0;
    if operands.is_empty() {
        chosen.extend(rows.iter());
    } else {
        for f in &operands {
            match std::fs::metadata(f) {
                Err(e) => {
                    c.error(format_args!("{f}: {}", fsx::err_text(&e)));
                    status = 1;
                }
                Ok(_) => match row_for(f, &rows) {
                    Some(i) => chosen.push(&rows[i]),
                    None => {
                        c.error(format_args!("{f}: can't find the file system"));
                        status = 1;
                    }
                },
            }
        }
    }
    let mut table: Vec<Vec<String>> = Vec::new();
    let size_header = match (human_base, posix) {
        (Some(_), _) => "Size".to_string(),
        (None, true) => format!("{}-blocks", block_name(block)),
        (None, false) => format!("{}-blocks", block_name(block)),
    };
    let size_header = if !posix && human_base.is_none() && block == 1024 {
        "1K-blocks".to_string()
    } else {
        size_header
    };
    let mut header = vec!["Filesystem".to_string()];
    if p.has('T') {
        header.push("Type".into());
    }
    header.extend([
        size_header,
        "Used".into(),
        if human_base.is_some() {
            "Avail".into()
        } else {
            "Available".into()
        },
        if posix {
            "Capacity".into()
        } else {
            "Use%".into()
        },
        "Mounted on".into(),
    ]);
    table.push(header);
    let fmt = |n: u64| match human_base {
        Some(b) => human(n, b),
        None => n.div_ceil(block).to_string(),
    };
    let (mut t_total, mut t_used, mut t_avail) = (0u64, 0u64, 0u64);
    let push = |r: &FsRow, table: &mut Vec<Vec<String>>| {
        let used = r.total.saturating_sub(r.free);
        let mut row = vec![r.source.clone()];
        if p.has('T') {
            row.push(r.kind.clone());
        }
        row.extend([
            fmt(r.total),
            fmt(used),
            fmt(r.avail),
            percent(used, r.avail),
            r.mount.clone(),
        ]);
        table.push(row);
    };
    for r in &chosen {
        push(r, &mut table);
        t_total += r.total;
        t_used += r.total.saturating_sub(r.free);
        t_avail += r.avail;
    }
    if p.has('\u{100}') {
        let mut row = vec!["total".to_string()];
        if p.has('T') {
            row.push("-".into());
        }
        row.extend([
            fmt(t_total),
            fmt(t_used),
            fmt(t_avail),
            percent(t_used, t_avail),
            "-".into(),
        ]);
        table.push(row);
    }
    print_table(c, &table, human_base.is_some(), p.has('T'));
    status
}

fn block_name(b: u64) -> String {
    match b {
        1024 => "1024".into(),
        1_048_576 => "1M".into(),
        other => other.to_string(),
    }
}

fn percent(used: u64, avail: u64) -> String {
    let denom = used + avail;
    if denom == 0 {
        return "-".into();
    }
    format!("{}%", (used as u128 * 100).div_ceil(denom as u128))
}

fn print_table(c: &mut Ctx, table: &[Vec<String>], human_cols: bool, typed: bool) {
    let cols = table[0].len();
    let mut width = vec![0usize; cols];
    for row in table {
        for (i, cell) in row.iter().enumerate() {
            width[i] = width[i].max(fsx::display_width(cell));
        }
    }
    width[0] = width[0].max(14);
    if human_cols {
        for (i, w) in width
            .iter_mut()
            .enumerate()
            .skip(1 + usize::from(typed))
            .take(3)
        {
            let _ = i;
            *w = (*w).max(5);
        }
    }
    let mut out = String::new();
    for row in table {
        for (i, cell) in row.iter().enumerate() {
            let left = i == 0 || i == cols - 1 || (typed && i == 1);
            if i > 0 {
                out.push(' ');
            }
            if i == cols - 1 {
                out.push_str(cell);
            } else if left {
                out.push_str(&format!("{cell:<w$}", w = width[i]));
            } else {
                out.push_str(&format!("{cell:>w$}", w = width[i]));
            }
        }
        out.push('\n');
    }
    c.out.s(&out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_sizes_and_percent() {
        assert_eq!(parse_block_size("1K"), Some(1024));
        assert_eq!(parse_block_size("4096"), Some(4096));
        assert_eq!(parse_block_size("M"), Some(1 << 20));
        assert_eq!(parse_block_size("zz"), None);
        assert_eq!(percent(62, 38), "62%");
        assert_eq!(percent(1, 2), "34%");
        assert_eq!(percent(0, 0), "-");
    }
}
