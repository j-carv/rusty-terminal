//! `touch`, `mkdir`, `rm`, `cp`, `mv`.

use crate::ctx::Ctx;
use crate::fsx::{self, Info, Kind, Time};
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::time as tm;
use std::fs::{self, FileTimes, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

/// Asks `question` on stderr and reads the answer from stdin: yes if it starts with y or Y.
fn ask(c: &mut Ctx, question: &str) -> bool {
    c.out.sync();
    let mut err = io::stderr();
    let _ = write!(err, "{}: {question}", c.name);
    let _ = err.flush();
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).is_ok()
        && matches!(line.trim_start().chars().next(), Some('y' | 'Y'))
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with(['/', '\\']) {
        format!("{dir}{name}")
    } else {
        let sep = if cfg!(windows) && dir.contains('\\') && !dir.contains('/') {
            '\\'
        } else {
            '/'
        };
        format!("{dir}{sep}{name}")
    }
}

fn describe(info: &Info) -> &'static str {
    match info.kind {
        Kind::Dir => "directory",
        Kind::Symlink => "symbolic link",
        Kind::File if info.size == 0 => "regular empty file",
        Kind::File => "regular file",
        Kind::Fifo => "fifo",
        Kind::Socket => "socket",
        Kind::BlockDev => "block special file",
        Kind::CharDev => "character special file",
        Kind::Other => "file",
    }
}

fn same_file(a: &str, b: &str) -> bool {
    #[cfg(unix)]
    {
        match (fsx::stat(a), fsx::stat(b)) {
            (Ok(x), Ok(y)) => x.dev == y.dev && x.ino == y.ino,
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(x), Ok(y)) => {
                x.to_string_lossy().to_lowercase() == y.to_string_lossy().to_lowercase()
            }
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------------------- touch

const TOUCH_OPTS: &[Opt] = &[
    flag('a', ""),
    flag('m', ""),
    flag('c', "no-create"),
    flag('f', ""),
    flag('h', "no-dereference"),
    val('d', "date"),
    val('t', ""),
    val('r', "reference"),
];

/// Sets access and/or modification time (`None` leaves it alone).
fn set_times(path: &str, atime: Option<Time>, mtime: Option<Time>) -> io::Result<()> {
    let mut oo = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS (also opens directories).
        oo.access_mode(0x100).custom_flags(0x0200_0000);
    }
    #[cfg(unix)]
    oo.read(true);
    let f = match oo.open(path) {
        Ok(f) => f,
        #[cfg(unix)]
        Err(_) => OpenOptions::new().write(true).open(path)?,
        #[cfg(not(unix))]
        Err(e) => return Err(e),
    };
    let mut t = FileTimes::new();
    if let Some(a) = atime {
        t = t.set_accessed(a.to_system());
    }
    if let Some(m) = mtime {
        t = t.set_modified(m.to_system());
    }
    f.set_times(t)
}

/// `[[CC]YY]MMDDhhmm[.ss]` for `touch -t`.
fn parse_stamp(s: &str, now: i64) -> Option<i64> {
    let (main, secs) = match s.split_once('.') {
        Some((m, sec)) => (m, sec.parse::<u32>().ok()?),
        None => (s, 0),
    };
    if !main.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |r: std::ops::Range<usize>| main.get(r)?.parse::<u32>().ok();
    let cur_year = tm::local(now).year;
    let (year, rest) = match main.len() {
        8 => (cur_year, 0),
        10 => {
            let yy = n(0..2)? as i64;
            (if yy < 69 { 2000 + yy } else { 1900 + yy }, 2)
        }
        12 => (n(0..4)? as i64, 4),
        _ => return None,
    };
    let (mo, d, h, mi) = (
        n(rest..rest + 2)?,
        n(rest + 2..rest + 4)?,
        n(rest + 4..rest + 6)?,
        n(rest + 6..rest + 8)?,
    );
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || secs > 61 {
        return None;
    }
    Some(tm::local_epoch(year, mo, d, h, mi, secs))
}

pub fn touch(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(TOUCH_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    if p.operands.is_empty() {
        return c.usage("missing file operand", 1);
    }
    let now = Time::now();
    let mut stamp = Time {
        secs: now.secs,
        nanos: now.nanos,
    };
    if let Some(r) = p.value('r') {
        match fsx::stat(r) {
            Ok(i) => stamp = i.mtime,
            Err(e) => {
                c.file_error("failed to get attributes of", r, &e);
                return 1;
            }
        }
    }
    if let Some(d) = p.value('d') {
        match tm::parse_date(d, now.secs, false) {
            Some(s) => stamp = Time { secs: s, nanos: 0 },
            None => {
                c.error(format_args!("invalid date format '{d}'"));
                return 1;
            }
        }
    }
    if let Some(t) = p.value('t') {
        match parse_stamp(t, now.secs) {
            Some(s) => stamp = Time { secs: s, nanos: 0 },
            None => {
                c.error(format_args!("invalid date format '{t}'"));
                return 1;
            }
        }
    }
    let (a, m) = (p.has('a'), p.has('m'));
    let (set_a, set_m) = (a || !m, m || !a);
    let mut status = 0;
    for (_, name) in &p.operands {
        if let Err(e) = touch_one(
            name,
            p.has('c'),
            set_a.then_some(stamp),
            set_m.then_some(stamp),
        ) {
            c.file_error("cannot touch", name, &e);
            status = 1;
        }
    }
    status
}

fn touch_one(
    name: &str,
    no_create: bool,
    atime: Option<Time>,
    mtime: Option<Time>,
) -> io::Result<()> {
    if name == "-" {
        return Ok(());
    }
    if fs::symlink_metadata(name).is_err() {
        if no_create {
            return Ok(());
        }
        OpenOptions::new().create(true).append(true).open(name)?;
    }
    set_times(name, atime, mtime)
}

// ---------------------------------------------------------------------------------------- mkdir

const MKDIR_OPTS: &[Opt] = &[flag('p', "parents"), flag('v', "verbose"), val('m', "mode")];

pub fn mkdir(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(MKDIR_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    if p.operands.is_empty() {
        return c.usage("missing operand", 1);
    }
    let mode = match p.value('m') {
        Some(m) => match u32::from_str_radix(m, 8) {
            Ok(v) if v <= 0o7777 => Some(v),
            _ => {
                c.error(format_args!("invalid mode '{m}'"));
                return 1;
            }
        },
        None => None,
    };
    let (parents, verbose) = (p.has('p'), p.has('v'));
    let mut status = 0;
    for (_, name) in &p.operands {
        if let Err((at, e)) = mkdir_one(c, name, parents, verbose, mode) {
            c.file_error("cannot create directory", &at, &e);
            status = 1;
        }
    }
    status
}

fn make_dir(path: &str, mode: Option<u32>) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut b = fs::DirBuilder::new();
        if let Some(m) = mode {
            b.mode(m);
        }
        b.create(path)
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        fs::DirBuilder::new().create(path)
    }
}

fn mkdir_one(
    c: &mut Ctx,
    name: &str,
    parents: bool,
    verbose: bool,
    mode: Option<u32>,
) -> Result<(), (String, io::Error)> {
    if !parents {
        make_dir(name, mode).map_err(|e| (name.to_string(), e))?;
        if verbose {
            c.out.s(&format!("mkdir: created directory '{name}'\n"));
        }
        return Ok(());
    }
    // Create each missing prefix, reporting the ones we actually made.
    let mut prefixes = Vec::new();
    let mut end = 0;
    for (i, ch) in name.char_indices() {
        if (ch == '/' || (cfg!(windows) && ch == '\\')) && i > end {
            prefixes.push(&name[..i]);
        }
        end = i;
    }
    prefixes.push(name.trim_end_matches(['/', '\\']));
    for pre in prefixes {
        if pre.is_empty() || (cfg!(windows) && pre.len() == 2 && pre.ends_with(':')) {
            continue;
        }
        match fs::metadata(pre) {
            Ok(m) if m.is_dir() => continue,
            Ok(_) => {
                return Err((
                    pre.to_string(),
                    io::Error::from(io::ErrorKind::NotADirectory),
                ))
            }
            Err(_) => {}
        }
        make_dir(pre, mode).map_err(|e| (pre.to_string(), e))?;
        if verbose {
            c.out.s(&format!("mkdir: created directory '{pre}'\n"));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------ rm

const RM_OPTS: &[Opt] = &[
    flag('r', "recursive"),
    flag('R', ""),
    flag('f', "force"),
    flag('i', ""),
    flag('I', ""),
    flag('v', "verbose"),
    flag('d', "dir"),
    long('\u{100}', "no-preserve-root", Arg::No),
    long('\u{101}', "preserve-root", Arg::Opt),
    long('\u{102}', "interactive", Arg::Opt),
];

struct Rm {
    force: bool,
    interactive: bool,
    recursive: bool,
    verbose: bool,
    dirs: bool,
    preserve_root: bool,
}

pub fn rm(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(RM_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut o = Rm {
        force: false,
        interactive: false,
        recursive: p.has('r') || p.has('R'),
        verbose: p.has('v'),
        dirs: p.has('d'),
        preserve_root: !p.has('\u{100}'),
    };
    for (id, v) in &p.opts {
        match id {
            'f' => (o.force, o.interactive) = (true, false),
            'i' => (o.interactive, o.force) = (true, false),
            '\u{102}' => o.interactive = !matches!(v.as_deref(), Some("never" | "no" | "none")),
            _ => {}
        }
    }
    if p.operands.is_empty() {
        if o.force {
            return 0;
        }
        return c.usage("missing operand", 1);
    }
    let mut status = 0;
    for (_, name) in &p.operands {
        if !rm_operand(c, name, &o) {
            status = 1;
        }
    }
    status
}

fn is_root(path: &str) -> bool {
    let t = path.trim_end_matches(['/', '\\']);
    (t.is_empty() && !path.is_empty()) || (cfg!(windows) && t.len() == 2 && t.ends_with(':'))
}

fn rm_operand(c: &mut Ctx, name: &str, o: &Rm) -> bool {
    let base = fsx::base_name(name);
    if o.recursive && (base == "." || base == "..") {
        c.error(format_args!(
            "refusing to remove '.' or '..' directory: skipping '{name}'"
        ));
        return false;
    }
    if o.recursive && o.preserve_root && is_root(name) {
        c.error(format_args!(
            "it is dangerous to operate recursively on '{name}'"
        ));
        c.error("use --no-preserve-root to override this failsafe");
        return false;
    }
    rm_path(c, name, o)
}

fn remove_file(path: &str) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied => {
            // Windows refuses to delete read-only files; Unix only looks at the directory.
            let mut perm = fs::metadata(path)?.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(path, perm)?;
            fs::remove_file(path)
        }
        other => other,
    }
}

fn remove_link(path: &str) -> io::Result<()> {
    remove_file(path).or_else(|e| fs::remove_dir(path).map_err(|_| e))
}

fn rm_path(c: &mut Ctx, path: &str, o: &Rm) -> bool {
    let info = match fsx::lstat(path) {
        Ok(i) => i,
        Err(e) => {
            if o.force && e.kind() == io::ErrorKind::NotFound {
                return true;
            }
            c.file_error("cannot remove", path, &e);
            return false;
        }
    };
    if info.is_dir() {
        if o.recursive {
            return rm_dir(c, path, o);
        }
        if !o.dirs {
            c.error(format_args!("cannot remove '{path}': Is a directory"));
            return false;
        }
        if o.interactive && !ask(c, &format!("remove directory '{path}'? ")) {
            return true;
        }
        return rm_report(c, path, fs::remove_dir(path), o, "removed directory");
    }
    if o.interactive && !ask(c, &format!("remove {} '{path}'? ", describe(&info))) {
        return true;
    }
    let r = if info.is_symlink() {
        remove_link(path)
    } else {
        remove_file(path)
    };
    rm_report(c, path, r, o, "removed")
}

fn rm_report(c: &mut Ctx, path: &str, r: io::Result<()>, o: &Rm, verb: &str) -> bool {
    match r {
        Ok(()) => {
            if o.verbose {
                c.out.s(&format!("{verb} '{path}'\n"));
            }
            true
        }
        Err(e) => {
            c.file_error("cannot remove", path, &e);
            false
        }
    }
}

fn rm_dir(c: &mut Ctx, path: &str, o: &Rm) -> bool {
    if o.interactive && !ask(c, &format!("descend into directory '{path}'? ")) {
        return true;
    }
    let mut ok = true;
    // `rm -r` visits entries in raw directory order (unlike `cp -r`, which goes by inode).
    match fs::read_dir(path) {
        Ok(rd) => {
            for e in rd.flatten() {
                ok &= rm_path(c, &join(path, &e.file_name().to_string_lossy()), o);
            }
        }
        Err(e) => {
            c.file_error("cannot remove", path, &e);
            return false;
        }
    }
    if !ok {
        return false;
    }
    if o.interactive && !ask(c, &format!("remove directory '{path}'? ")) {
        return true;
    }
    rm_report(c, path, fs::remove_dir(path), o, "removed directory")
}

// ------------------------------------------------------------------------------------------ cp

const CP_OPTS: &[Opt] = &[
    flag('r', "recursive"),
    flag('R', ""),
    flag('a', "archive"),
    flag('f', "force"),
    flag('i', "interactive"),
    flag('n', "no-clobber"),
    flag('v', "verbose"),
    flag('p', ""),
    flag('u', ""),
    long('\u{102}', "update", Arg::Opt),
    flag('T', "no-target-directory"),
    flag('L', "dereference"),
    flag('P', "no-dereference"),
    flag('H', ""),
    flag('d', ""),
    val('t', "target-directory"),
    optval('\u{100}', "preserve"),
    long('\u{101}', "remove-destination", Arg::No),
];

#[derive(Clone)]
struct Cp {
    recursive: bool,
    force: bool,
    interactive: bool,
    no_clobber: bool,
    verbose: bool,
    preserve: bool,
    update: bool,
    deref: bool,
}

pub fn cp(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(CP_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let archive = p.has('a');
    let recursive = p.has('r') || p.has('R') || archive;
    let mut deref = !recursive;
    for (id, _) in &p.opts {
        match id {
            'L' => deref = true,
            'P' | 'd' | 'a' => deref = false,
            _ => {}
        }
    }
    let o = Cp {
        recursive,
        force: p.has('f'),
        interactive: p.has('i'),
        no_clobber: p.has('n') || update_mode(&p) == Some("none"),
        verbose: p.has('v'),
        preserve: p.has('p') || archive || p.has('\u{100}'),
        update: p.has('u') || matches!(update_mode(&p), Some("older")),
        deref,
    };
    let Some((dest, sources)) = split_dest(c, &p) else {
        return 1;
    };
    let dest_is_dir = !p.has('T') && fsx::stat(&dest).is_ok_and(|i| i.is_dir());
    if sources.len() > 1 && !dest_is_dir {
        return target_error(c, &dest);
    }
    let mut ok = true;
    for src in &sources {
        let target = if dest_is_dir {
            join(&dest, fsx::base_name(src))
        } else {
            dest.clone()
        };
        ok &= cp_item(c, src, &target, &o);
    }
    i32::from(!ok)
}

/// Splits operands into (destination, sources) honouring `-t`, with the GNU usage errors.
fn split_dest(c: &mut Ctx, p: &opts::Parsed) -> Option<(String, Vec<String>)> {
    let mut ops = p.operand_strings();
    if let Some(t) = p.value('t') {
        if ops.is_empty() {
            c.usage("missing file operand", 1);
            return None;
        }
        return Some((t.to_string(), ops));
    }
    match ops.len() {
        0 => {
            c.usage("missing file operand", 1);
            None
        }
        1 => {
            c.usage(
                format_args!("missing destination file operand after '{}'", ops[0]),
                1,
            );
            None
        }
        _ => {
            let dest = ops.pop()?;
            Some((dest, ops))
        }
    }
}

/// Value of `--update[=WHEN]`: `Some("older")` when given without a value.
fn update_mode(p: &opts::Parsed) -> Option<&str> {
    p.opts
        .iter()
        .rev()
        .find(|(i, _)| *i == '\u{102}')
        .map(|(_, v)| v.as_deref().unwrap_or("older"))
}

fn target_error(c: &mut Ctx, dest: &str) -> i32 {
    let why = match fsx::stat(dest) {
        Ok(_) => "Not a directory".to_string(),
        Err(e) => fsx::err_text(&e),
    };
    c.error(format_args!("target '{dest}': {why}"));
    1
}

fn cp_item(c: &mut Ctx, src: &str, dst: &str, o: &Cp) -> bool {
    let info = match fsx::stat_opt(src, o.deref) {
        Ok(i) => i,
        Err(e) => {
            c.file_error("cannot stat", src, &e);
            return false;
        }
    };
    match info.kind {
        Kind::Dir => {
            if !o.recursive {
                c.error(format_args!("-r not specified; omitting directory '{src}'"));
                return false;
            }
            cp_dir(c, src, dst, &info, o)
        }
        Kind::Symlink => cp_symlink(c, src, dst, o),
        Kind::File => cp_file(c, src, dst, &info, o),
        _ => {
            c.error(format_args!("cannot copy special file '{src}'"));
            false
        }
    }
}

fn cp_file(c: &mut Ctx, src: &str, dst: &str, info: &Info, o: &Cp) -> bool {
    if let Ok(d) = fsx::stat(dst) {
        if same_file(src, dst) {
            c.error(format_args!("'{src}' and '{dst}' are the same file"));
            return false;
        }
        if d.is_dir() {
            c.error(format_args!(
                "cannot overwrite directory '{dst}' with non-directory"
            ));
            return false;
        }
        if o.no_clobber || (o.update && d.mtime >= info.mtime) {
            return true;
        }
        if o.interactive && !ask(c, &format!("overwrite '{dst}'? ")) {
            return false;
        }
    }
    let mut r = fs::copy(src, dst).map(|_| ());
    if let Err(e) = &r {
        if o.force && e.kind() == io::ErrorKind::PermissionDenied && remove_file(dst).is_ok() {
            r = fs::copy(src, dst).map(|_| ());
        }
    }
    if let Err(e) = r {
        c.error(format_args!(
            "cannot create regular file '{dst}': {}",
            fsx::err_text(&e)
        ));
        return false;
    }
    if o.preserve {
        let _ = set_times(dst, Some(info.atime), Some(info.mtime));
    }
    if o.verbose {
        c.out.s(&format!("'{src}' -> '{dst}'\n"));
    }
    true
}

fn make_symlink(target: &Path, link: &str) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        let is_dir = fs::metadata(target).is_ok_and(|m| m.is_dir());
        if is_dir {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        }
    }
}

fn cp_symlink(c: &mut Ctx, src: &str, dst: &str, o: &Cp) -> bool {
    let target = match fs::read_link(src) {
        Ok(t) => t,
        Err(e) => {
            c.file_error("cannot read symbolic link", src, &e);
            return false;
        }
    };
    if fs::symlink_metadata(dst).is_ok() {
        if o.no_clobber {
            return true;
        }
        if o.interactive && !ask(c, &format!("overwrite '{dst}'? ")) {
            return false;
        }
        let _ = remove_link(dst);
    }
    if let Err(e) = make_symlink(&target, dst) {
        c.error(format_args!(
            "cannot create symbolic link '{dst}': {}",
            fsx::err_text(&e)
        ));
        return false;
    }
    if o.verbose {
        c.out.s(&format!("'{src}' -> '{dst}'\n"));
    }
    true
}

/// True when `dst` is (or would be created) inside `src`, in the cases GNU rejects up front: an
/// existing destination under the source, or a new one whose parent is strictly below it.
/// A new destination directly in the source is created first and skipped when the walk meets it.
fn inside_source(src: &str, dst: &str, dst_exists: bool) -> bool {
    let Ok(s) = fs::canonicalize(src) else {
        return false;
    };
    if dst_exists {
        return fs::canonicalize(dst).is_ok_and(|d| d.starts_with(&s));
    }
    let parent = Path::new(dst)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::canonicalize(parent).is_ok_and(|p| p != s && p.starts_with(&s))
}

fn cp_dir(c: &mut Ctx, src: &str, dst: &str, info: &Info, o: &Cp) -> bool {
    let existed = match fs::metadata(dst) {
        Ok(m) if m.is_dir() => true,
        Ok(_) => {
            c.error(format_args!(
                "cannot overwrite non-directory '{dst}' with directory '{src}'"
            ));
            return false;
        }
        Err(_) => false,
    };
    if inside_source(src, dst, existed) {
        c.error(format_args!(
            "cannot copy a directory, '{src}', into itself, '{dst}'"
        ));
        return false;
    }
    if !existed {
        if let Err(e) = fs::create_dir(dst) {
            c.error(format_args!(
                "cannot create directory '{dst}': {}",
                fsx::err_text(&e)
            ));
            return false;
        }
        if o.verbose {
            c.out.s(&format!("'{src}' -> '{dst}'\n"));
        }
    }
    // Like GNU, a destination inside the source is created first and skipped (with an error)
    // when the walk meets it, so the other entries are still copied.
    let dst_canon = fs::canonicalize(dst).ok();
    let mut ok = true;
    match fsx::dir_names_walk_order(src) {
        Ok(names) => {
            for n in names {
                let child = join(src, &n);
                if dst_canon.is_some() && fs::canonicalize(&child).ok() == dst_canon {
                    c.error(format_args!(
                        "cannot copy a directory, '{src}', into itself, '{dst}'"
                    ));
                    ok = false;
                    continue;
                }
                ok &= cp_item(c, &child, &join(dst, &n), o);
            }
        }
        Err(e) => {
            c.file_error("cannot open directory", src, &e);
            ok = false;
        }
    }
    if !existed {
        copy_dir_mode(dst, info);
    }
    if o.preserve {
        let _ = set_times(dst, Some(info.atime), Some(info.mtime));
    }
    ok
}

/// Gives a freshly created directory the mode of the source (limited by the umask).
fn copy_dir_mode(dst: &str, info: &Info) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = fs::metadata(dst) {
            let created = m.permissions().mode() & 0o777;
            let _ = fs::set_permissions(dst, fs::Permissions::from_mode(info.mode & created));
        }
    }
    let _ = (dst, info);
}

// ------------------------------------------------------------------------------------------ mv

const MV_OPTS: &[Opt] = &[
    flag('f', "force"),
    flag('i', "interactive"),
    flag('n', "no-clobber"),
    flag('v', "verbose"),
    flag('u', ""),
    long('\u{102}', "update", Arg::Opt),
    flag('T', "no-target-directory"),
    val('t', "target-directory"),
];

pub fn mv(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(MV_OPTS, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut interactive = false;
    for (id, _) in &p.opts {
        match id {
            'i' => interactive = true,
            'f' => interactive = false,
            _ => {}
        }
    }
    let no_clobber = p.has('n') || update_mode(&p) == Some("none");
    let verbose = p.has('v');
    let update = p.has('u') || update_mode(&p) == Some("older");
    let Some((dest, sources)) = split_dest(c, &p) else {
        return 1;
    };
    let dest_is_dir = !p.has('T') && fsx::stat(&dest).is_ok_and(|i| i.is_dir());
    if sources.len() > 1 && !dest_is_dir {
        return target_error(c, &dest);
    }
    let mut ok = true;
    for src in &sources {
        let target = if dest_is_dir {
            join(&dest, fsx::base_name(src))
        } else {
            dest.clone()
        };
        ok &= mv_item(c, src, &target, interactive, no_clobber, verbose, update);
    }
    i32::from(!ok)
}

fn mv_item(
    c: &mut Ctx,
    src: &str,
    dst: &str,
    interactive: bool,
    no_clobber: bool,
    verbose: bool,
    update: bool,
) -> bool {
    let sinfo = match fsx::lstat(src) {
        Ok(i) => i,
        Err(e) => {
            c.file_error("cannot stat", src, &e);
            return false;
        }
    };
    if let Ok(d) = fsx::lstat(dst) {
        if same_file(src, dst) && !(cfg!(windows) && src != dst) {
            c.error(format_args!("'{src}' and '{dst}' are the same file"));
            return false;
        }
        if no_clobber {
            c.error(format_args!("not replacing '{dst}'"));
            return false;
        }
        if update && d.mtime >= sinfo.mtime {
            return true;
        }
        if sinfo.is_dir() && !d.is_dir() {
            c.error(format_args!(
                "cannot overwrite non-directory '{dst}' with directory '{src}'"
            ));
            return false;
        }
        if !sinfo.is_dir() && d.is_dir() {
            c.error(format_args!(
                "cannot overwrite directory '{dst}' with non-directory"
            ));
            return false;
        }
        if interactive && !ask(c, &format!("overwrite '{dst}'? ")) {
            return false;
        }
    }
    if sinfo.is_dir() {
        if let (Ok(s), Ok(d)) = (
            fs::canonicalize(src),
            fs::canonicalize(
                PathBuf::from(dst)
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new(".")),
            ),
        ) {
            if d.starts_with(&s) {
                c.error(format_args!(
                    "cannot move '{src}' to a subdirectory of itself, '{dst}'"
                ));
                return false;
            }
        }
    }
    let renamed = match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            move_across_devices(c, src, dst, &sinfo)
        }
        Err(e) => Err(e),
    };
    match renamed {
        Ok(()) => {
            if verbose {
                c.out.s(&format!("renamed '{src}' -> '{dst}'\n"));
            }
            true
        }
        Err(e) => {
            c.error(format_args!(
                "cannot move '{src}' to '{dst}': {}",
                fsx::err_text(&e)
            ));
            false
        }
    }
}

/// Copy then delete, for a move between file systems.
fn move_across_devices(c: &mut Ctx, src: &str, dst: &str, info: &Info) -> io::Result<()> {
    let o = Cp {
        recursive: true,
        force: true,
        interactive: false,
        no_clobber: false,
        verbose: false,
        preserve: true,
        update: false,
        deref: false,
    };
    if !cp_item(c, src, dst, &o) {
        return Err(io::Error::other("copy failed"));
    }
    let rm = Rm {
        force: true,
        interactive: false,
        recursive: true,
        verbose: false,
        dirs: true,
        preserve_root: true,
    };
    let _ = info;
    if rm_path(c, src, &rm) {
        Ok(())
    } else {
        Err(io::Error::other("cannot remove source after copy"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_stamps() {
        std::env::set_var("TZ", "UTC");
        assert_eq!(
            parse_stamp("202001020304.05", 0),
            Some(1_577_923_200 + 11_045)
        );
        assert_eq!(parse_stamp("2001020304", 0), Some(1_577_923_200 + 11_040));
        assert_eq!(parse_stamp("bogus", 0), None);
        assert_eq!(parse_stamp("1313020304", 0), None);
    }

    #[test]
    fn root_detection() {
        assert!(is_root("/"));
        assert!(is_root("//"));
        assert!(!is_root("/a"));
        assert!(!is_root(""));
    }

    #[test]
    fn joining() {
        assert_eq!(join("a", "b"), "a/b");
        assert_eq!(join("a/", "b"), "a/b");
        assert_eq!(join("/", "b"), "/b");
    }
}
