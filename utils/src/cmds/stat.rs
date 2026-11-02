//! `stat`: the default multi-line report, `-c FORMAT`, `--printf`, `-t`, `-L`.

use super::ls::{mode_string, shell_quote};
use crate::ctx::Ctx;
use crate::fsx::{self, Info, Kind, Time};
use crate::opts::{self, flag, long, val, Arg, Opt};
use crate::time as tm;

const SPEC: &[Opt] = &[
    flag('L', "dereference"),
    val('c', "format"),
    long('\u{100}', "printf", Arg::Req),
    flag('t', "terse"),
    flag('f', "file-system"),
];

fn type_bits(k: Kind) -> u32 {
    match k {
        Kind::File | Kind::Other => 0o100_000,
        Kind::Dir => 0o040_000,
        Kind::Symlink => 0o120_000,
        Kind::Fifo => 0o010_000,
        Kind::Socket => 0o140_000,
        Kind::BlockDev => 0o060_000,
        Kind::CharDev => 0o020_000,
    }
}

fn type_name(i: &Info) -> &'static str {
    match i.kind {
        Kind::File | Kind::Other if i.size == 0 => "regular empty file",
        Kind::File | Kind::Other => "regular file",
        Kind::Dir => "directory",
        Kind::Symlink => "symbolic link",
        Kind::Fifo => "fifo",
        Kind::Socket => "socket",
        Kind::BlockDev => "block special file",
        Kind::CharDev => "character special file",
    }
}

fn dev_major(d: u64) -> u64 {
    ((d >> 8) & 0xfff) | ((d >> 32) & !0xfff)
}

fn dev_minor(d: u64) -> u64 {
    (d & 0xff) | ((d >> 12) & !0xff)
}

fn human_time(t: Time) -> String {
    tm::format("%Y-%m-%d %H:%M:%S.%N %z", &tm::local(t.secs), t.nanos)
}

struct Subject<'a> {
    name: &'a str,
    info: Info,
    link: Option<String>,
}

impl Subject<'_> {
    fn quoted(&self, always: bool) -> String {
        let q = shell_quote(self.name, true, always);
        match &self.link {
            Some(t) => format!("{q} -> {}", shell_quote(t, true, always)),
            None => q,
        }
    }

    /// Expansion of one `%` directive.
    fn field(&self, ch: char) -> Option<String> {
        let i = &self.info;
        let time = |t: Option<Time>, secs: bool| match (t, secs) {
            (Some(t), false) => human_time(t),
            (Some(t), true) => t.secs.to_string(),
            (None, false) => "-".to_string(),
            (None, true) => "0".to_string(),
        };
        Some(match ch {
            'a' => format!("{:o}", i.mode & 0o7777),
            'A' => mode_string(i),
            'b' => i.blocks.to_string(),
            'B' => "512".into(),
            'd' => i.dev.to_string(),
            'D' => format!("{:x}", i.dev),
            'f' => format!("{:x}", type_bits(i.kind) | (i.mode & 0o7777)),
            'F' => type_name(i).into(),
            'g' => i.gid.to_string(),
            'G' => fsx::group_name(i.gid),
            'h' => i.nlink.to_string(),
            'i' => i.ino.to_string(),
            'm' => "/".into(),
            'n' => self.name.to_string(),
            'N' => self.quoted(true),
            'o' => "4096".into(),
            's' => i.size.to_string(),
            't' => format!("{:x}", dev_major(i.rdev)),
            'T' => format!("{:x}", dev_minor(i.rdev)),
            'u' => i.uid.to_string(),
            'U' => fsx::user_name(i.uid),
            'w' => time(i.btime, false),
            'W' => time(i.btime, true),
            'x' => time(Some(i.atime), false),
            'X' => time(Some(i.atime), true),
            'y' => time(Some(i.mtime), false),
            'Y' => time(Some(i.mtime), true),
            'z' => time(Some(i.ctime), false),
            'Z' => time(Some(i.ctime), true),
            _ => return None,
        })
    }

    fn format(&self, fmt: &str, escapes: bool) -> String {
        let mut out = String::new();
        let mut it = fmt.chars();
        while let Some(ch) = it.next() {
            match ch {
                '%' => match it.next() {
                    Some('%') => out.push('%'),
                    Some(d) => match self.field(d) {
                        Some(v) => out.push_str(&v),
                        None => {
                            out.push('?');
                        }
                    },
                    None => out.push('%'),
                },
                '\\' if escapes => match it.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    Some('0') => out.push('\0'),
                    Some('a') => out.push('\x07'),
                    Some('e') => out.push('\x1b'),
                    Some(o) => {
                        out.push('\\');
                        out.push(o);
                    }
                    None => out.push('\\'),
                },
                c => out.push(c),
            }
        }
        out
    }

    fn default_report(&self) -> String {
        let i = &self.info;
        let dev = format!("{},{}", dev_major(i.dev), dev_minor(i.dev));
        let mut s = String::new();
        s.push_str(&format!("  File: {}\n", self.quoted(false)));
        s.push_str(&format!(
            "  Size: {:<10}\tBlocks: {:<10} IO Block: {:<6} {}\n",
            i.size,
            i.blocks,
            4096,
            type_name(i)
        ));
        s.push_str(&format!(
            "Device: {dev}\tInode: {:<10}  Links: {}\n",
            i.ino, i.nlink
        ));
        s.push_str(&format!(
            "Access: ({:04o}/{})  Uid: ({:>5}/{:>8})   Gid: ({:>5}/{:>8})\n",
            i.mode & 0o7777,
            mode_string(i),
            i.uid,
            fsx::user_name(i.uid),
            i.gid,
            fsx::group_name(i.gid)
        ));
        s.push_str(&format!(
            "Access: {}\nModify: {}\nChange: {}\n",
            human_time(i.atime),
            human_time(i.mtime),
            human_time(i.ctime)
        ));
        s.push_str(&format!(
            " Birth: {}\n",
            i.btime.map_or("-".to_string(), human_time)
        ));
        s
    }

    fn terse(&self) -> String {
        let i = &self.info;
        format!(
            "{} {} {} {:x} {} {} {:x} {} {} {:x} {:x} {} {} {} {} {}\n",
            self.name,
            i.size,
            i.blocks,
            type_bits(i.kind) | (i.mode & 0o7777),
            i.uid,
            i.gid,
            i.dev,
            i.ino,
            i.nlink,
            dev_major(i.rdev),
            dev_minor(i.rdev),
            i.atime.secs,
            i.mtime.secs,
            i.ctime.secs,
            i.btime.map_or(0, |t| t.secs),
            4096
        )
    }
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    if p.has('f') {
        return c.usage("file system status is not supported", 1);
    }
    let files = p.operand_strings();
    if files.is_empty() {
        return c.usage("missing operand", 1);
    }
    let mut status = 0;
    for f in &files {
        let mut info = match fsx::stat_opt(f, p.has('L')) {
            Ok(i) => i,
            Err(e) => {
                c.error(format_args!("cannot statx '{f}': {}", fsx::err_text(&e)));
                status = 1;
                continue;
            }
        };
        fsx::fill_ids(&mut info, f);
        let link = if info.is_symlink() {
            std::fs::read_link(f)
                .ok()
                .map(|t| t.to_string_lossy().into_owned())
        } else {
            None
        };
        let s = Subject {
            name: f,
            info,
            link,
        };
        let out = if let Some(fmt) = p.value('\u{100}') {
            s.format(fmt, true)
        } else if let Some(fmt) = p.value('c') {
            format!("{}\n", s.format(fmt, false))
        } else if p.has('t') {
            s.terse()
        } else {
            s.default_report()
        };
        c.out.s(&out);
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_numbers() {
        // 0xfe00 is 254:0 in the Linux encoding.
        assert_eq!((dev_major(0xfe00), dev_minor(0xfe00)), (254, 0));
        assert_eq!((dev_major(0x801), dev_minor(0x801)), (8, 1));
    }

    #[test]
    fn raw_mode_bits() {
        assert_eq!(type_bits(Kind::Dir), 0o040_000);
        assert_eq!(type_bits(Kind::File) | 0o644, 0o100_644);
    }
}
