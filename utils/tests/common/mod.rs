//! Test helpers: temporary fixtures and a runner that executes a command with the GNU tool and
//! with `rusty-utils`, so the two can be compared byte for byte.

#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const BIN: &str = env!("CARGO_BIN_EXE_rusty-utils");

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A throw-away directory, removed on drop.
pub struct Fx {
    /// Working directory of the commands under test.
    pub dir: PathBuf,
    base: PathBuf,
}

impl Fx {
    pub fn new() -> Fx {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        // A private parent keeps `..` (and its link count) stable while other tests run.
        let base =
            std::env::temp_dir().join(format!("rusty-utils-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir = base.join("w");
        fs::create_dir_all(&dir).unwrap();
        Fx { dir, base }
    }

    pub fn path(&self, p: &str) -> PathBuf {
        self.dir.join(p)
    }

    pub fn file(&self, p: &str, content: &str) -> &Fx {
        self.bytes(p, content.as_bytes())
    }

    pub fn bytes(&self, p: &str, content: &[u8]) -> &Fx {
        let path = self.path(p);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
        self
    }

    pub fn dir(&self, p: &str) -> &Fx {
        fs::create_dir_all(self.path(p)).unwrap();
        self
    }

    #[cfg(unix)]
    pub fn link(&self, target: &str, p: &str) -> &Fx {
        std::os::unix::fs::symlink(target, self.path(p)).unwrap();
        self
    }

    #[cfg(unix)]
    pub fn chmod(&self, p: &str, mode: u32) -> &Fx {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(self.path(p), fs::Permissions::from_mode(mode)).unwrap();
        self
    }

    pub fn mtime(&self, p: &str, secs: u64) -> &Fx {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let f = fs::File::open(self.path(p)).unwrap();
        f.set_times(fs::FileTimes::new().set_modified(t).set_accessed(t))
            .unwrap();
        self
    }

    /// The classic fixture most ls/find/du tests use.
    pub fn standard() -> Fx {
        let fx = Fx::new();
        fx.file("a.txt", "hello\nworld\n")
            .file("B.txt", "bee\n")
            .file("c", "")
            .file(".hidden", "h\n")
            .file("sp ace.txt", "sp\n")
            .file("big.bin", &"x".repeat(5000))
            .file("sub/inner.rs", "fn main() {}\n")
            .file("sub/deep/z.txt", "zed\nzed\n")
            .file("sub/deep/y.log", "why\n")
            .dir("empty");
        #[cfg(unix)]
        {
            fx.file("run.sh", "#!/bin/sh\n").chmod("run.sh", 0o755);
            fx.link("a.txt", "lnk")
                .link("nowhere", "orphan")
                .link("sub", "sublink");
        }
        for (i, f) in [
            "a.txt",
            "B.txt",
            "c",
            ".hidden",
            "sp ace.txt",
            "big.bin",
            "sub/inner.rs",
            "sub/deep/z.txt",
            "sub/deep/y.log",
        ]
        .iter()
        .enumerate()
        {
            fx.mtime(f, 1_500_000_000 + i as u64 * 86_400 * 9 + 777);
        }
        #[cfg(unix)]
        fx.mtime("run.sh", 1_600_000_000);
        fx
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Res {
    pub out: Vec<u8>,
    pub err: String,
    pub code: i32,
}

impl Res {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
}

/// Drops the help hints GNU adds to usage errors (ours are terse on purpose).
fn strip_hints(err: &str) -> String {
    err.lines()
        .filter(|l| {
            !l.starts_with("Try '")
                && !l.starts_with("diff: Try '")
                && !l.starts_with("Valid arguments are:")
                && !l.starts_with("  - '")
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

pub struct Run<'a> {
    pub cwd: &'a Path,
    pub stdin: Option<&'a [u8]>,
    pub env: Vec<(&'a str, &'a str)>,
}

impl<'a> Run<'a> {
    pub fn new(cwd: &'a Path) -> Run<'a> {
        Run {
            cwd,
            stdin: None,
            env: Vec::new(),
        }
    }

    pub fn stdin(mut self, s: &'a [u8]) -> Self {
        self.stdin = Some(s);
        self
    }

    pub fn env(mut self, k: &'a str, v: &'a str) -> Self {
        self.env.push((k, v));
        self
    }

    fn command(&self, mut c: Command) -> Command {
        c.current_dir(self.cwd)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .env("HOME", "/nonexistent");
        for (k, v) in &self.env {
            c.env(k, v);
        }
        c
    }

    fn exec(&self, mut c: Command) -> Res {
        c.stdin(if self.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        let mut child = c.spawn().expect("spawn");
        if let Some(input) = self.stdin {
            let mut si = child.stdin.take().unwrap();
            let data = input.to_vec();
            std::thread::spawn(move || {
                let _ = si.write_all(&data);
            });
        }
        let o = child.wait_with_output().unwrap();
        Res {
            out: o.stdout,
            err: strip_hints(&String::from_utf8_lossy(&o.stderr)),
            code: o.status.code().unwrap_or(-1),
        }
    }

    pub fn gnu(&self, prog: &str, args: &[&str]) -> Res {
        let abs = format!("/usr/bin/{prog}");
        let mut c = Command::new(if Path::new(&abs).exists() {
            abs.as_str()
        } else {
            prog
        });
        {
            use std::os::unix::process::CommandExt;
            c.arg0(prog);
        }
        c.args(args);
        self.exec(self.command(c))
    }

    pub fn ours(&self, prog: &str, args: &[&str]) -> Res {
        let mut c = Command::new(BIN);
        c.arg(prog).args(args);
        self.exec(self.command(c))
    }
}

/// Runs `prog args` with GNU and with us in the fixture and asserts the same stdout and status.
pub fn same(fx: &Fx, prog: &str, args: &[&str]) -> Res {
    same_run(Run::new(&fx.dir), prog, args)
}

pub fn same_run(r: Run, prog: &str, args: &[&str]) -> Res {
    let (g, o) = (r.gnu(prog, args), r.ours(prog, args));
    assert_eq!(
        String::from_utf8_lossy(&o.out),
        String::from_utf8_lossy(&g.out),
        "stdout differs for `{prog} {args:?}` (left = ours, right = GNU)"
    );
    assert_eq!(o.out, g.out, "stdout bytes differ for `{prog} {args:?}`");
    assert_eq!(
        o.code, g.code,
        "exit status differs for `{prog} {args:?}`\nours stderr: {}\nGNU stderr: {}",
        o.err, g.err
    );
    g
}

/// Like `same` but also compares stderr.
pub fn same_err(fx: &Fx, prog: &str, args: &[&str]) -> Res {
    let r = Run::new(&fx.dir);
    let (g, o) = (r.gnu(prog, args), r.ours(prog, args));
    assert_eq!(
        o.err, g.err,
        "stderr differs for `{prog} {args:?}` (left = ours, right = GNU)"
    );
    assert_eq!(
        o.out,
        g.out,
        "stdout differs for `{prog} {args:?}`: {:?} vs {:?}",
        o.text(),
        g.text()
    );
    assert_eq!(o.code, g.code, "exit status differs for `{prog} {args:?}`");
    g
}

pub fn same_stdin(fx: &Fx, prog: &str, args: &[&str], input: &str) -> Res {
    same_run(Run::new(&fx.dir).stdin(input.as_bytes()), prog, args)
}

/// Sorted listing of a tree: path, kind, size, mode, mtime and (for files) content hash-ish.
pub fn snapshot(root: &Path) -> String {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let mut names: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let p = e.path();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
            let m = fs::symlink_metadata(&p).unwrap();
            let t = m.file_type();
            let kind = if t.is_symlink() {
                format!("link->{}", fs::read_link(&p).unwrap().display())
            } else if t.is_dir() {
                "dir".to_string()
            } else {
                let data = fs::read(&p).unwrap();
                let head = String::from_utf8_lossy(&data[..data.len().min(24)])
                    .escape_debug()
                    .to_string();
                format!("file:{}:{head}", data.len())
            };
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                format!("{:o}", m.permissions().mode() & 0o7777)
            };
            #[cfg(not(unix))]
            let mode = String::new();
            let mt = m
                .modified()
                .unwrap()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            // Times of files created during the run (after the fixture's) are not comparable.
            let mt = if t.is_dir() || mt >= 1_700_000_000 {
                0
            } else {
                mt
            };
            out.push(format!("{rel} {kind} {mode} {mt}"));
            if t.is_dir() {
                walk(base, &p, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.join("\n")
}

/// Runs the same command sequence with GNU and with us on identical fixtures (built by `setup`)
/// and compares each command's output and status plus the final tree.
pub fn scenario(setup: fn() -> Fx, cmds: &[&[&str]]) {
    scenario_in(setup, cmds, &[]);
}

/// `inputs[i]` is the stdin of command `i` (when present).
pub fn scenario_in(setup: fn() -> Fx, cmds: &[&[&str]], inputs: &[&str]) {
    let (a, b) = (setup(), setup());
    for (i, cmd) in cmds.iter().enumerate() {
        fn mk<'a>(fx: &'a Fx, inputs: &[&'a str], i: usize) -> Run<'a> {
            let mut r = Run::new(&fx.dir);
            if let Some(s) = inputs.get(i) {
                r = r.stdin(s.as_bytes());
            }
            r
        }
        let g = mk(&a, inputs, i).gnu(cmd[0], &cmd[1..]);
        let o = mk(&b, inputs, i).ours(cmd[0], &cmd[1..]);
        assert_eq!(o.text(), g.text(), "stdout differs for {cmd:?}");
        assert_eq!(o.err, g.err, "stderr differs for {cmd:?}");
        assert_eq!(o.code, g.code, "status differs for {cmd:?}");
    }
    let (ours, gnu) = (snapshot(&b.dir), snapshot(&a.dir));
    if ours != gnu {
        let (lo, lg): (Vec<_>, Vec<_>) = (ours.lines().collect(), gnu.lines().collect());
        let only_ours: Vec<_> = lo.iter().filter(|l| !lg.contains(l)).collect();
        let only_gnu: Vec<_> = lg.iter().filter(|l| !lo.contains(l)).collect();
        panic!("final trees differ\nonly ours: {only_ours:#?}\nonly GNU: {only_gnu:#?}");
    }
}
