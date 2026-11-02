//! File system helpers shared by the applets: GNU-like error texts and a portable `stat`.
//!
//! On Windows the Unix-only fields are synthesised in a sensible way: directories are `755`,
//! files `644`, read-only files lose their write bits, files with an executable extension get
//! the execute bits, hard-link counts and file indexes come from `GetFileInformationByHandle`
//! (only when asked for: it opens the file), and owner/group are the user name and `None`.

use std::fs::{self, File, Metadata};
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The message GNU tools print for an I/O error (no `(os error N)` suffix, Unix wording for
/// the common kinds so scripts behave the same on every OS).
pub fn err_text(e: &io::Error) -> String {
    use io::ErrorKind::*;
    let fixed = match e.kind() {
        NotFound => "No such file or directory",
        PermissionDenied => "Permission denied",
        AlreadyExists => "File exists",
        IsADirectory => "Is a directory",
        NotADirectory => "Not a directory",
        DirectoryNotEmpty => "Directory not empty",
        _ => "",
    };
    if !fixed.is_empty() {
        return fixed.to_string();
    }
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Time {
    pub secs: i64,
    pub nanos: u32,
}

impl From<SystemTime> for Time {
    fn from(t: SystemTime) -> Time {
        match t.duration_since(UNIX_EPOCH) {
            Ok(d) => Time {
                secs: d.as_secs() as i64,
                nanos: d.subsec_nanos(),
            },
            Err(e) => {
                let d = e.duration();
                let (s, n) = (d.as_secs() as i64, d.subsec_nanos());
                if n == 0 {
                    Time { secs: -s, nanos: 0 }
                } else {
                    Time {
                        secs: -s - 1,
                        nanos: 1_000_000_000 - n,
                    }
                }
            }
        }
    }
}

impl Time {
    pub fn now() -> Time {
        SystemTime::now().into()
    }

    pub fn to_system(self) -> SystemTime {
        if self.secs >= 0 {
            UNIX_EPOCH + std::time::Duration::new(self.secs as u64, self.nanos)
        } else {
            UNIX_EPOCH - std::time::Duration::new((-self.secs) as u64, 0)
                + std::time::Duration::new(0, self.nanos)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    Symlink,
    Fifo,
    Socket,
    BlockDev,
    CharDev,
    Other,
}

/// Portable subset of `struct stat`.
#[derive(Clone, Debug)]
pub struct Info {
    pub kind: Kind,
    pub size: u64,
    /// Permission bits plus setuid/setgid/sticky (`0o7777`).
    pub mode: u32,
    pub nlink: u64,
    pub uid: u32,
    pub gid: u32,
    pub ino: u64,
    pub dev: u64,
    /// 512-byte blocks allocated.
    pub blocks: u64,
    pub mtime: Time,
    pub atime: Time,
    pub ctime: Time,
    pub btime: Option<Time>,
    /// Windows hidden/system attribute (always false on Unix).
    pub hidden: bool,
    /// Device number of a block/char device (0 elsewhere).
    pub rdev: u64,
}

impl Info {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir
    }

    pub fn is_symlink(&self) -> bool {
        self.kind == Kind::Symlink
    }

    pub fn is_file(&self) -> bool {
        self.kind == Kind::File
    }

    /// Any execute bit set.
    pub fn is_exec(&self) -> bool {
        self.mode & 0o111 != 0
    }
}

/// `lstat`: does not follow a final symlink.
pub fn lstat(path: &str) -> io::Result<Info> {
    fs::symlink_metadata(path).map(|m| info_of(&m, path))
}

/// `stat`: follows symlinks.
pub fn stat(path: &str) -> io::Result<Info> {
    fs::metadata(path).map(|m| info_of(&m, path))
}

/// `stat` or `lstat` depending on `follow`.
pub fn stat_opt(path: &str, follow: bool) -> io::Result<Info> {
    if follow {
        stat(path)
    } else {
        lstat(path)
    }
}

#[cfg(unix)]
pub fn info_of(m: &Metadata, _path: &str) -> Info {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let t = m.file_type();
    let kind = if t.is_symlink() {
        Kind::Symlink
    } else if t.is_dir() {
        Kind::Dir
    } else if t.is_file() {
        Kind::File
    } else if t.is_fifo() {
        Kind::Fifo
    } else if t.is_socket() {
        Kind::Socket
    } else if t.is_block_device() {
        Kind::BlockDev
    } else if t.is_char_device() {
        Kind::CharDev
    } else {
        Kind::Other
    };
    let t = |s: i64, n: i64| Time {
        secs: s,
        nanos: n as u32,
    };
    Info {
        kind,
        size: m.size(),
        mode: m.mode() & 0o7777,
        nlink: m.nlink(),
        uid: m.uid(),
        gid: m.gid(),
        ino: m.ino(),
        dev: m.dev(),
        blocks: m.blocks(),
        mtime: t(m.mtime(), m.mtime_nsec()),
        atime: t(m.atime(), m.atime_nsec()),
        ctime: t(m.ctime(), m.ctime_nsec()),
        btime: m.created().ok().map(Time::from),
        hidden: false,
        rdev: m.rdev(),
    }
}

#[cfg(windows)]
pub fn info_of(m: &Metadata, path: &str) -> Info {
    use std::os::windows::fs::MetadataExt;
    const READONLY: u32 = 0x1;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    let attrs = m.file_attributes();
    let t = m.file_type();
    let kind = if t.is_symlink() {
        Kind::Symlink
    } else if t.is_dir() {
        Kind::Dir
    } else if t.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    let mut mode = match kind {
        Kind::Dir => 0o755,
        Kind::Symlink => 0o777,
        _ => 0o644,
    };
    if kind == Kind::File && is_exec_name(path) {
        mode |= 0o111;
    }
    if attrs & READONLY != 0 && kind != Kind::Symlink {
        mode &= !0o222;
    }
    let mtime = m.modified().map(Time::from).unwrap_or_default();
    let size = m.len();
    Info {
        kind,
        size,
        mode,
        nlink: 1,
        uid: 0,
        gid: 0,
        ino: 0,
        dev: 0,
        blocks: size.div_ceil(4096) * 8,
        mtime,
        atime: m.accessed().map(Time::from).unwrap_or(mtime),
        ctime: mtime,
        btime: m.created().ok().map(Time::from),
        hidden: attrs & (HIDDEN | SYSTEM) != 0,
        rdev: 0,
    }
}

/// Fills the hard-link count and file index (Windows: opens the file; Unix: already there).
#[cfg(windows)]
pub fn fill_ids(info: &mut Info, path: &str) {
    if info.kind != Kind::File {
        return;
    }
    if let Ok(f) = File::open(path) {
        if let Some((links, index)) = crate::sys::file_ids(&f) {
            info.nlink = links as u64;
            info.ino = index;
        }
    }
}

#[cfg(unix)]
pub fn fill_ids(_info: &mut Info, _path: &str) {}

/// True when the file name has an executable extension (Windows notion of "executable").
pub fn is_exec_name(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    matches!(
        ext.as_deref(),
        Some("exe" | "com" | "bat" | "cmd" | "ps1" | "msi")
    )
}

/// Opens a file for reading; a directory gives the `Is a directory` error on every OS.
pub fn open(path: &str) -> io::Result<File> {
    if Path::new(path).is_dir() {
        return Err(io::Error::from(io::ErrorKind::IsADirectory));
    }
    File::open(path)
}

/// Names in a directory in the order GNU's tree walkers (`cp -r`, `rm -r`) visit them: by inode
/// number on Unix (cheap on disk and what `fts` does), by name elsewhere.
pub fn dir_names_walk_order(dir: &str) -> io::Result<Vec<String>> {
    let mut items: Vec<(u64, String)> = Vec::new();
    for e in fs::read_dir(dir)? {
        let e = e?;
        #[cfg(unix)]
        let ino = std::os::unix::fs::DirEntryExt::ino(&e);
        #[cfg(not(unix))]
        let ino = 0;
        items.push((ino, e.file_name().to_string_lossy().into_owned()));
    }
    items.sort();
    Ok(items.into_iter().map(|(_, n)| n).collect())
}

/// Names in a directory in raw directory order (what `find`, `du`, `rm -r` and `grep -r` follow).
pub fn dir_names_raw(dir: &str) -> io::Result<Vec<String>> {
    let mut v = Vec::new();
    for e in fs::read_dir(dir)? {
        v.push(e?.file_name().to_string_lossy().into_owned());
    }
    Ok(v)
}

/// Owner name of a uid: `/etc/passwd` on Unix, `USERNAME` on Windows.
pub fn user_name(uid: u32) -> String {
    name_from_file("/etc/passwd", uid)
        .or_else(|| {
            cfg!(windows)
                .then(|| std::env::var("USERNAME").ok())
                .flatten()
        })
        .unwrap_or_else(|| uid.to_string())
}

/// Group name of a gid: `/etc/group` on Unix, `None` on Windows.
pub fn group_name(gid: u32) -> String {
    if cfg!(windows) {
        return "None".to_string();
    }
    name_from_file("/etc/group", gid).unwrap_or_else(|| gid.to_string())
}

fn name_from_file(file: &str, id: u32) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    text.lines().find_map(|l| {
        let mut f = l.split(':');
        let name = f.next()?;
        let num: u32 = f.nth(1)?.parse().ok()?;
        (num == id).then(|| name.to_string())
    })
}

/// Columns a character takes on a terminal: 0 for controls and combining marks, 2 for wide
/// (CJK, emoji), 1 otherwise.
pub fn char_width(c: char) -> usize {
    let u = c as u32;
    if c.is_control()
        || (0x300..=0x36F).contains(&u)
        || (0x200B..=0x200F).contains(&u)
        || (0xFE00..=0xFE0F).contains(&u)
    {
        return 0;
    }
    let wide = (0x1100..=0x115F).contains(&u)
        || (0x2E80..=0xA4CF).contains(&u)
        || (0xAC00..=0xD7A3).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFE30..=0xFE6F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || (0xFFE0..=0xFFE6).contains(&u)
        || (0x1F300..=0x1F64F).contains(&u)
        || (0x1F900..=0x1F9FF).contains(&u)
        || (0x20000..=0x3FFFD).contains(&u);
    if wide {
        2
    } else {
        1
    }
}

/// Terminal width of a string (see [`char_width`]); escape sequences are not interpreted.
pub fn display_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// Strips the Windows verbatim prefix that `canonicalize` adds (`\\?\C:\x` -> `C:\x`).
pub fn strip_verbatim(p: String) -> String {
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        p
    }
}

/// `dir` + separator + `name`, using the separator the user typed (`\` on Windows when the
/// directory has no `/`).
pub fn join_path(dir: &str, name: &str) -> String {
    if dir.ends_with(['/', '\\']) {
        return format!("{dir}{name}");
    }
    let sep = if cfg!(windows) && !(dir.contains('/') && !dir.contains('\\')) {
        '\\'
    } else {
        '/'
    };
    format!("{dir}{sep}{name}")
}

/// True when the path separator characters of the host appear in `s`.
pub fn is_sep(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// Last path component the way `basename` sees it, honouring `\` and drive letters on Windows.
pub fn base_name(path: &str) -> &str {
    let t = path.trim_end_matches(is_sep);
    if t.is_empty() {
        return if path.is_empty() { "" } else { &path[..1] };
    }
    let start = t.rfind(is_sep).map_or(0, |i| i + 1);
    let b = &t[start..];
    if cfg!(windows) && start == 0 && b.len() == 2 && b.ends_with(':') {
        return "";
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_texts() {
        let e = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(err_text(&e), "No such file or directory");
        let e = io::Error::other("boom");
        assert_eq!(err_text(&e), "boom");
    }

    #[test]
    fn negative_times() {
        let t = Time::from(UNIX_EPOCH - std::time::Duration::new(1, 500_000_000));
        assert_eq!(
            t,
            Time {
                secs: -2,
                nanos: 500_000_000
            }
        );
        assert_eq!(Time::from(t.to_system()), t);
    }

    #[test]
    fn base_names() {
        assert_eq!(base_name("a/b/c.txt"), "c.txt");
        assert_eq!(base_name("a/b/"), "b");
        assert_eq!(base_name("/"), "/");
        assert_eq!(base_name("x"), "x");
    }
}
