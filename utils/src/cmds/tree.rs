//! `tree`: a directory listing drawn with box characters (not POSIX, but everybody likes it).
//! `-a -d -L N -I PAT -P PAT -f -F -C -n -A --dirsfirst --noreport --charset=ascii`.

use crate::collate;
use crate::color::{self, LsColors, Mode};
use crate::ctx::Ctx;
use crate::fsx::{self, Info};
use crate::glob;
use crate::opts::{self, flag, long, val, Arg, Opt};

const SPEC: &[Opt] = &[
    flag('a', "all"),
    flag('d', "dirs-only"),
    val('L', "level"),
    val('I', "ignore"),
    val('P', "pattern"),
    flag('f', "full-path"),
    flag('F', "classify"),
    flag('C', "color"),
    flag('n', "no-color"),
    flag('A', "ansi"),
    long('\u{100}', "dirsfirst", Arg::No),
    long('\u{101}', "noreport", Arg::No),
    long('\u{102}', "charset", Arg::Req),
];

struct Style {
    tee: &'static str,
    last: &'static str,
    bar: &'static str,
    blank: &'static str,
}

const UNICODE: Style = Style {
    tee: "\u{251c}\u{2500}\u{2500} ",
    last: "\u{2514}\u{2500}\u{2500} ",
    bar: "\u{2502}   ",
    blank: "    ",
};
const ASCII: Style = Style {
    tee: "|-- ",
    last: "`-- ",
    bar: "|   ",
    blank: "    ",
};

struct Tree {
    all: bool,
    dirs_only: bool,
    max_level: Option<usize>,
    ignore: Vec<String>,
    pattern: Vec<String>,
    full_path: bool,
    classify: bool,
    colors: Option<LsColors>,
    dirs_first: bool,
    style: &'static Style,
    dirs: usize,
    files: usize,
}

struct Item {
    name: String,
    path: String,
    info: Info,
    is_dir: bool,
}

/// Any of the `|`-separated patterns matches.
fn matches_any(pats: &[String], name: &str) -> bool {
    pats.iter()
        .flat_map(|p| p.split('|'))
        .any(|p| glob::matches(p, name, cfg!(windows)))
}

impl Tree {
    fn items(&self, dir: &str) -> Option<Vec<Item>> {
        let rd = std::fs::read_dir(dir).ok()?;
        let mut v: Vec<Item> = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !self.all && name.starts_with('.') {
                continue;
            }
            if matches_any(&self.ignore, &name) {
                continue;
            }
            let path = fsx::join_path(dir, &name);
            let Ok(info) = fsx::lstat(&path) else {
                continue;
            };
            if info.hidden && !self.all {
                continue;
            }
            // Symbolic links to directories are listed but not entered.
            let is_dir = info.is_dir();
            if self.dirs_only && !is_dir {
                continue;
            }
            if !is_dir && !self.pattern.is_empty() && !matches_any(&self.pattern, &name) {
                continue;
            }
            v.push(Item {
                name,
                path,
                info,
                is_dir,
            });
        }
        v.sort_by(|a, b| {
            if self.dirs_first && a.is_dir != b.is_dir {
                return b.is_dir.cmp(&a.is_dir);
            }
            collate::cmp(&a.name, &b.name)
        });
        Some(v)
    }

    fn label(&self, it: &Item) -> String {
        let shown = if self.full_path {
            it.path.clone()
        } else {
            it.name.clone()
        };
        let mut s = match &self.colors {
            Some(p) => match code_for(p, it) {
                Some(code) => color::paint(&code, &shown),
                None => shown,
            },
            None => shown,
        };
        if self.classify {
            if it.is_dir {
                s.push('/');
            } else if it.info.is_exec() && !it.info.is_symlink() {
                s.push('*');
            }
        }
        if it.info.is_symlink() {
            if let Ok(t) = std::fs::read_link(&it.path) {
                s.push_str(" -> ");
                s.push_str(&fsx::strip_verbatim(t.to_string_lossy().into_owned()));
            }
        }
        s
    }

    fn walk(&mut self, c: &mut Ctx, dir: &str, prefix: &str, depth: usize) {
        if self.max_level.is_some_and(|m| depth > m) {
            return;
        }
        let Some(items) = self.items(dir) else {
            return;
        };
        let n = items.len();
        for (i, it) in items.iter().enumerate() {
            let last = i + 1 == n;
            let line = format!(
                "{prefix}{}{}\n",
                if last {
                    self.style.last
                } else {
                    self.style.tee
                },
                self.label(it)
            );
            c.out.s(&line);
            if it.is_dir {
                self.dirs += 1;
                let child_prefix = format!(
                    "{prefix}{}",
                    if last {
                        self.style.blank
                    } else {
                        self.style.bar
                    }
                );
                self.walk(c, &it.path, &child_prefix, depth + 1);
            } else {
                self.files += 1;
            }
        }
    }
}

/// SGR code for an entry using the `LS_COLORS` palette.
fn code_for(p: &LsColors, it: &Item) -> Option<String> {
    let key = if it.info.is_symlink() {
        "ln"
    } else if it.is_dir {
        "di"
    } else if it.info.is_exec() {
        "ex"
    } else {
        return p.by_name(&it.name).map(String::from);
    };
    p.get(key).map(String::from)
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let max_level = match p.value('L') {
        None => None,
        Some(v) => match v.parse::<usize>() {
            Ok(n) if n > 0 => Some(n),
            _ => return c.usage("Invalid level, must be greater than 0.", 1),
        },
    };
    let ascii = p.has('A')
        || p.value('\u{102}')
            .is_some_and(|s| s.eq_ignore_ascii_case("ascii"));
    let mode = if p.has('C') {
        Mode::Always
    } else if p.has('n') {
        Mode::Never
    } else {
        Mode::Auto
    };
    let colors = color::enabled(mode)
        .then(LsColors::from_env)
        .filter(|p| !p.is_empty());
    let mut t = Tree {
        all: p.has('a'),
        dirs_only: p.has('d'),
        max_level,
        ignore: p.values('I').into_iter().map(String::from).collect(),
        pattern: p.values('P').into_iter().map(String::from).collect(),
        full_path: p.has('f'),
        classify: p.has('F'),
        colors,
        dirs_first: p.has('\u{100}'),
        style: if ascii { &ASCII } else { &UNICODE },
        dirs: 0,
        files: 0,
    };
    let mut roots = p.operand_strings();
    if roots.is_empty() {
        roots.push(".".into());
    }
    let mut status = 0;
    for r in &roots {
        let root_info = fsx::stat(r);
        match root_info {
            Ok(i) if i.is_dir() => {
                c.out.s(&format!("{r}\n"));
                t.walk(c, r, "", 1);
            }
            Ok(_) => {
                c.out.s(&format!("{r} [error opening dir]\n"));
                status = 2;
            }
            Err(_) => {
                c.out.s(&format!("{r} [error opening dir]\n"));
                status = 2;
            }
        }
    }
    if !p.has('\u{101}') {
        let plural =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut line = format!("\n{}", plural(t.dirs, "directory", "directories"));
        if !t.dirs_only {
            line.push_str(&format!(", {}", plural(t.files, "file", "files")));
        }
        line.push('\n');
        c.out.s(&line);
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternatives_in_patterns() {
        let pats = vec!["*.o|*.a".to_string()];
        assert!(matches_any(&pats, "x.o"));
        assert!(matches_any(&pats, "libx.a"));
        assert!(!matches_any(&pats, "x.c"));
    }
}
