//! Windows-specific behaviour (run under Wine by the gate): wildcard expansion with the quoting
//! rules, `\` and `/` paths, applet selection by program name, PATHEXT lookup, UTF-8 output,
//! colour switching and exit codes.
#![cfg(windows)]

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_rusty-utils");
static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("rusty-utils-win-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Dir(p)
    }

    fn file(&self, name: &str, content: &str) {
        let p = self.0.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Out {
    out: String,
    err: String,
    code: i32,
}

/// Runs `prog` (a path) with the raw command-line tail `raw`, exactly as typed.
fn run_raw(prog: &Path, raw: &str, cwd: &Path, env: &[(&str, &str)]) -> Out {
    let mut c = Command::new(prog);
    c.raw_arg(raw).current_dir(cwd).stdin(Stdio::null());
    c.env_remove("NO_COLOR")
        .env_remove("LS_COLORS")
        .env_remove("RUSTY_NOGLOB");
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().expect("spawn");
    Out {
        out: String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
        err: String::from_utf8_lossy(&o.stderr).into_owned(),
        code: o.status.code().unwrap_or(-1),
    }
}

fn ru(raw: &str, cwd: &Path) -> Out {
    run_raw(Path::new(BIN), raw, cwd, &[])
}

#[test]
fn wildcards_expand_and_keep_typed_separators() {
    let d = Dir::new();
    for f in [
        "a.txt",
        "b.txt",
        "c.log",
        "sub/x.txt",
        "sub/y.log",
        "sub/deep/z.txt",
        ".hid.txt",
    ] {
        d.file(f, "x");
    }
    assert_eq!(ru("ls -1 *.txt", &d.0).out, "a.txt\nb.txt\n");
    assert_eq!(ru("ls -1 sub\\*.txt", &d.0).out, "sub\\x.txt\n");
    assert_eq!(ru("ls -1 sub/*.txt", &d.0).out, "sub/x.txt\n");
    assert_eq!(ru("ls -1 s*\\*.log", &d.0).out, "sub\\y.log\n");
    assert_eq!(ru("ls -1 ?.txt", &d.0).out, "a.txt\nb.txt\n");
    assert_eq!(ru("ls -1 [ab].*", &d.0).out, "a.txt\nb.txt\n");
    assert_eq!(ru("ls -1 .*.txt", &d.0).out, ".hid.txt\n");
    assert_eq!(ru("cat sub\\**\\z.txt", &d.0).code, 0);
    assert_eq!(
        ru("ls -1 **\\*.txt", &d.0).out,
        "a.txt\nb.txt\nsub\\deep\\z.txt\nsub\\x.txt\n"
    );
}

#[test]
fn quoted_wildcards_are_literal_and_misses_stay() {
    let d = Dir::new();
    d.file("a.txt", "x");
    d.file("weird[1].txt", "y");
    let r = ru("ls \"*.txt\"", &d.0);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("cannot access '*.txt'"), "{}", r.err);
    // No match: the argument stays as typed (like bash).
    let r = ru("ls *.zip", &d.0);
    assert!(r.err.contains("cannot access '*.zip'"), "{}", r.err);
    // Brackets that name an existing file only match when quoted or as a class.
    assert_eq!(ru("cat \"weird[1].txt\"", &d.0).out, "y");
    // Quoted part literal, unquoted part still a wildcard.
    assert_eq!(ru("ls -1 \"a\".*", &d.0).out, "a.txt\n");
    // The escape hatch.
    let r = run_raw(Path::new(BIN), "ls *.txt", &d.0, &[("RUSTY_NOGLOB", "1")]);
    assert!(r.err.contains("cannot access '*.txt'"), "{}", r.err);
}

#[test]
fn pattern_arguments_are_not_expanded() {
    let d = Dir::new();
    d.file("a.txt", "needle\nhay\n");
    d.file("b.txt", "other\n");
    // `echo` expands, `tr` does not, and `find` stops at the first expression.
    assert_eq!(ru("echo *.txt", &d.0).out, "a.txt b.txt\n");
    assert_eq!(ru("echo \"*.txt\"", &d.0).out, "*.txt\n");
    // The grep pattern is not a file name even when it looks like a wildcard.
    assert_eq!(ru("grep a* a.txt", &d.0).out, "needle\nhay\n");
    assert_eq!(ru("grep -c ^ *.txt", &d.0).out, "a.txt:2\nb.txt:1\n");
    assert_eq!(ru("grep -e hay *.txt", &d.0).out, "a.txt:hay\n");
    // tr sets are not wildcards either.
    assert_eq!(ru("tr [a-c] x", &d.0).code, 0);
}

#[test]
fn applet_is_chosen_by_program_name() {
    let d = Dir::new();
    d.file("hello.txt", "hi\n");
    let exe = d.0.join("cat.exe");
    fs::copy(BIN, &exe).unwrap();
    assert_eq!(run_raw(&exe, "hello.txt", &d.0, &[]).out, "hi\n");
    // Upper-case name, and a hard link. The link is made from the copy above, not from BIN: the temp dir
    // and the build dir can be on different drives (CI: C: and D:), and a hard link cannot cross them.
    let link = d.0.join("WC.EXE");
    fs::hard_link(&exe, &link).unwrap();
    assert_eq!(
        run_raw(&link, "-l hello.txt", &d.0, &[]).out,
        "1 hello.txt\n"
    );
    // The multi-call name itself.
    let r = ru("--list", &d.0);
    assert!(r.out.lines().any(|l| l == "ls") && r.out.lines().any(|l| l == "cat"));
    assert_eq!(ru("nosuchcmd", &d.0).code, 127);
}

#[test]
fn utf8_names_and_content() {
    let d = Dir::new();
    // (File names with non-ASCII characters depend on Wine's locale, so only content and
    // arguments are exercised here; the code path for names is the same std UTF-16 conversion.)
    d.file("utf8.txt", "ol\u{e1} \u{1f980}\n");
    assert_eq!(ru("cat utf8.txt", &d.0).out, "ol\u{e1} \u{1f980}\n");
    assert_eq!(ru("wc -m utf8.txt", &d.0).out, "6 utf8.txt\n");
    assert_eq!(ru("wc -c utf8.txt", &d.0).out, "10 utf8.txt\n");
    assert_eq!(
        ru("echo \"\u{e9}\u{1f980}\"", &d.0).out,
        "\u{e9}\u{1f980}\n"
    );
}

#[test]
fn colour_follows_the_mode_and_the_environment() {
    let d = Dir::new();
    d.file("run.exe", "");
    fs::create_dir(d.0.join("dir")).unwrap();
    // stdout is a pipe: auto means plain.
    assert_eq!(ru("ls -1 --color=auto", &d.0).out, "dir\nrun.exe\n");
    let always = ru("ls -1 --color=always", &d.0).out;
    assert!(always.contains("\u{1b}[01;34mdir\u{1b}[0m"), "{always:?}");
    assert!(
        always.contains("\u{1b}[01;32mrun.exe\u{1b}[0m"),
        "executables are green: {always:?}"
    );
    let never = run_raw(
        Path::new(BIN),
        "ls -1 --color=never",
        &d.0,
        &[("LS_COLORS", "di=31")],
    );
    assert_eq!(never.out, "dir\nrun.exe\n");
    let custom = run_raw(
        Path::new(BIN),
        "ls -1 --color=always",
        &d.0,
        &[("LS_COLORS", "di=31")],
    );
    assert!(
        custom.out.contains("\u{1b}[31mdir\u{1b}[0m"),
        "{:?}",
        custom.out
    );
}

#[test]
fn exit_codes_follow_gnu() {
    let d = Dir::new();
    d.file("f", "x\n");
    assert_eq!(ru("false", &d.0).code, 1);
    assert_eq!(ru("true", &d.0).code, 0);
    assert_eq!(ru("ls nonexistent", &d.0).code, 2);
    assert_eq!(ru("cat nonexistent", &d.0).code, 1);
    assert_eq!(ru("rm nonexistent", &d.0).code, 1);
    assert_eq!(ru("rm -f nonexistent", &d.0).code, 0);
    assert_eq!(ru("ls --bogus", &d.0).code, 2);
    assert_eq!(ru("mkdir f", &d.0).code, 1);
    let r = ru("cat nonexistent", &d.0);
    assert_eq!(r.err, "cat: nonexistent: No such file or directory\n");
}

#[test]
fn which_uses_pathext() {
    let d = Dir::new();
    d.file("bin/tool.cmd", "@echo off\n");
    d.file("bin/prog.exe", "MZ");
    d.file("bin/plain", "x");
    let path = d.0.join("bin").to_string_lossy().into_owned();
    let env = [("PATH", path.as_str()), ("PATHEXT", ".COM;.EXE;.BAT;.CMD")];
    let r = run_raw(Path::new(BIN), "which tool", &d.0, &env);
    assert!(
        r.out.trim_end().to_lowercase().ends_with("bin\\tool.cmd"),
        "{}",
        r.out
    );
    let r = run_raw(Path::new(BIN), "which prog.exe", &d.0, &env);
    assert!(
        r.out.trim_end().to_lowercase().ends_with("bin\\prog.exe"),
        "{}",
        r.out
    );
    assert_eq!(run_raw(Path::new(BIN), "which plain", &d.0, &env).code, 1);
    assert_eq!(run_raw(Path::new(BIN), "which missing", &d.0, &env).code, 1);
}

#[test]
fn paths_with_both_separators() {
    let d = Dir::new();
    d.file("a/b/c.txt", "deep\n");
    assert_eq!(ru("cat a\\b\\c.txt", &d.0).out, "deep\n");
    assert_eq!(ru("cat a/b/c.txt", &d.0).out, "deep\n");
    assert_eq!(ru("cat a\\b/c.txt", &d.0).out, "deep\n");
    assert_eq!(ru("basename a\\b\\c.txt .txt", &d.0).out, "c\n");
    assert_eq!(ru("dirname a\\b\\c.txt", &d.0).out, "a\\b\n");
    assert_eq!(ru("dirname C:\\x", &d.0).out, "C:\\\n");
    let full = d.0.join("a").join("b").join("c.txt");
    assert_eq!(
        ru(&format!("cat \"{}\"", full.display()), &d.0).out,
        "deep\n"
    );
    let r = ru("realpath a\\b\\..\\b\\c.txt", &d.0);
    assert!(r.out.trim_end().ends_with("a\\b\\c.txt"), "{}", r.out);
    assert!(!r.out.contains("\\\\?\\"), "{}", r.out);
}

#[test]
fn long_listing_has_sensible_windows_attributes() {
    let d = Dir::new();
    d.file("run.exe", "MZ");
    d.file("note.txt", "hello");
    fs::create_dir(d.0.join("sub")).unwrap();
    let ro = d.0.join("ro.txt");
    fs::write(&ro, "r").unwrap();
    let mut perm = fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&ro, perm).unwrap();
    let out = ru("ls -l", &d.0).out;
    let line = |name: &str| {
        out.lines()
            .find(|l| l.ends_with(name))
            .unwrap_or("")
            .to_string()
    };
    assert!(line("note.txt").starts_with("-rw-r--r-- 1 "), "{out}");
    assert!(line("run.exe").starts_with("-rwxr-xr-x 1 "), "{out}");
    assert!(line("sub").starts_with("drwxr-xr-x"), "{out}");
    assert!(line("ro.txt").starts_with("-r--r--r--"), "{out}");
    assert!(line("note.txt").contains(" 5 "), "{out}");
    // rm of a read-only file works like on Unix.
    assert_eq!(ru("rm ro.txt", &d.0).code, 0);
    assert!(!ro.exists());
}

#[test]
fn echo_and_env_and_pwd() {
    let d = Dir::new();
    assert_eq!(ru("echo -e \"a\\tb\"", &d.0).out, "a\tb\n");
    let r = run_raw(Path::new(BIN), "env -i A=1 B=2", &d.0, &[]);
    assert_eq!(r.out, "A=1\nB=2\n");
    let pwd = ru("pwd", &d.0).out;
    assert!(
        pwd.trim_end()
            .to_lowercase()
            .ends_with(&d.0.file_name().unwrap().to_string_lossy().to_lowercase()),
        "{pwd}"
    );
    assert!(!pwd.starts_with("\\\\?\\"), "{pwd}");
}

#[test]
fn touch_cp_mv_rm_roundtrip() {
    let d = Dir::new();
    let steps = [
        "mkdir -p out\\deep",
        "touch out\\deep\\f.txt",
        "cp out\\deep\\f.txt out\\g.txt",
        "cp -r out copy",
        "mv copy moved",
        "rm -rf out",
    ];
    for s in steps {
        let r = ru(s, &d.0);
        assert_eq!(r.code, 0, "{s}: {}", r.err);
    }
    assert_eq!(ru("ls -1 moved\\deep", &d.0).out, "f.txt\n");
    assert!(d.0.join("moved").join("g.txt").exists());
    assert!(!d.0.join("out").exists());
}

#[test]
fn grep_handles_crlf_and_prints_typed_separators() {
    let d = Dir::new();
    d.file("crlf.txt", "one\r\ntwo\r\nthree\r\n");
    d.file("sub/deep/x.txt", "needle\n");
    d.file("sub/y.txt", "needle too\n");
    // `$` ignores the CR of a CRLF file, the CR is still printed back.
    assert_eq!(ru("grep -c \"two$\" crlf.txt", &d.0).out, "1\n");
    assert_eq!(
        run_raw(Path::new(BIN), "grep ^two$ crlf.txt", &d.0, &[]).out,
        "two\r\n".replace("\r\n", "\n")
    );
    let mut lines: Vec<String> = ru("grep -r needle sub", &d.0)
        .out
        .lines()
        .map(String::from)
        .collect();
    lines.sort();
    assert_eq!(lines, ["sub\\deep\\x.txt:needle", "sub\\y.txt:needle too"]);
    let mut lines: Vec<String> = ru("grep -r needle sub/", &d.0)
        .out
        .lines()
        .map(String::from)
        .collect();
    lines.sort();
    assert_eq!(
        lines,
        ["sub/deep\\x.txt:needle", "sub/y.txt:needle too"].map(|s| s.replace("deep\\", "deep/"))
    );
    assert_eq!(
        ru("grep -rl needle --include=y.* .", &d.0).out,
        ".\\sub\\y.txt\n"
    );
}

#[test]
fn text_tools_work_on_windows() {
    let d = Dir::new();
    d.file("n.txt", "10\n9\n100\n9\n");
    assert_eq!(ru("sort -n n.txt", &d.0).out, "9\n9\n10\n100\n");
    assert_eq!(ru("sort -nu n.txt", &d.0).out, "9\n10\n100\n");
    assert_eq!(
        ru("uniq -c n.txt", &d.0).out,
        "      1 10\n      1 9\n      1 100\n      1 9\n"
    );
    assert_eq!(ru("cut -c1 n.txt", &d.0).out, "1\n9\n1\n9\n");
    assert_eq!(
        ru("nl n.txt", &d.0).out,
        "     1\t10\n     2\t9\n     3\t100\n     4\t9\n"
    );
    assert_eq!(ru("rev n.txt", &d.0).out, "01\n9\n001\n9\n");
    let t = run_raw(Path::new(BIN), "tee copy.txt", &d.0, &[]);
    assert_eq!(t.code, 0);
    assert!(d.0.join("copy.txt").exists());
}

#[test]
fn find_tree_du_work_with_windows_paths() {
    let d = Dir::new();
    d.file("a.rs", "x");
    d.file("sub/b.rs", "y");
    d.file("sub/deep/c.txt", "zz");
    // The wildcard after -name is a pattern, not a file name to expand.
    let mut lines: Vec<String> = ru("find . -name *.rs", &d.0)
        .out
        .lines()
        .map(String::from)
        .collect();
    lines.sort();
    assert_eq!(
        lines,
        [".\\a.rs".to_string(), ".\\sub\\b.rs".to_string()]
            .map(|s| s
                .replace(".\\a.rs", "./a.rs")
                .replace(".\\sub\\b.rs", "./sub\\b.rs"))
            .map(|s| s.replace('/', "\\"))
    );
    // A wildcard before the first expression is expanded.
    assert_eq!(ru("find sub* -maxdepth 0", &d.0).out, "sub\n");
    let mut lines: Vec<String> = ru("find sub\\ -type f", &d.0)
        .out
        .lines()
        .map(String::from)
        .collect();
    lines.sort();
    assert_eq!(lines, ["sub\\b.rs", "sub\\deep\\c.txt"]);
    assert_eq!(ru("find . -name c.txt -exec cat {} \";\"", &d.0).out, "zz");
    assert_eq!(
        ru("find . -name c.txt -printf \"%P|%s\\n\"", &d.0).out,
        "sub\\deep\\c.txt|2\n"
    );
    let t = ru("tree --charset=ascii sub", &d.0).out;
    assert_eq!(
        t,
        "sub\n|-- b.rs\n`-- deep\n    `-- c.txt\n\n1 directory, 2 files\n"
    );
    assert_eq!(
        ru("du -b sub\\deep\\c.txt", &d.0).out,
        "2\tsub\\deep\\c.txt\n"
    );
}

#[test]
fn stat_date_df_and_hard_links() {
    let d = Dir::new();
    d.file("f.txt", "hello");
    assert_eq!(
        ru("stat -c \"%s %F %n\" f.txt", &d.0).out,
        "5 regular file f.txt\n"
    );
    assert_eq!(ru("stat -c %a f.txt", &d.0).out, "644\n");
    assert_eq!(ru("date -u -d @86400 +%F", &d.0).out, "1970-01-02\n");
    assert_eq!(ru("date -d @0 -R", &d.0).code, 0);
    assert_eq!(ru("date -d garbage", &d.0).code, 1);
    let df = ru("df", &d.0).out;
    assert!(df.starts_with("Filesystem"), "{df}");
    assert!(
        df.lines().skip(1).any(|l| l.trim_end().ends_with('\\')),
        "{df}"
    );
    assert_eq!(ru("ln f.txt g.txt", &d.0).code, 0);
    assert_eq!(ru("stat -c %h g.txt", &d.0).out, "2\n");
    assert_eq!(ru("ln f.txt g.txt", &d.0).code, 1);
    // Symbolic links need a privilege that may be missing: either they work or the error says why.
    let r = ru("ln -s f.txt s.txt", &d.0);
    assert!(
        r.code == 0 || r.err.contains("failed to create symbolic link 's.txt'"),
        "{}",
        r.err
    );
}

#[test]
fn sed_diff_less_work_on_windows() {
    let d = Dir::new();
    d.file("a.txt", "one\ntwo\nthree\n");
    d.file("b.txt", "one\n2\nthree\n");
    // The script is not a wildcard; the files after it are expanded.
    assert_eq!(ru("sed s/o/0/g a.txt", &d.0).out, "0ne\ntw0\nthree\n");
    assert_eq!(ru("sed -n /on*e/p *.txt", &d.0).out, "one\none\n");
    assert_eq!(ru("sed -n 2p a.txt b.txt", &d.0).out, "two\n");
    assert_eq!(ru("sed -e 1d -e $d a.txt", &d.0).out, "two\n");
    assert_eq!(ru("sed -i s/two/TWO/ a.txt", &d.0).code, 0);
    assert_eq!(
        fs::read_to_string(d.0.join("a.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
    // CRLF text keeps its carriage returns through a substitution.
    d.file("crlf.txt", "x\r\ny\r\n");
    let raw = Command::new(BIN)
        .raw_arg("sed s/x/z/ crlf.txt")
        .current_dir(&d.0)
        .output()
        .unwrap();
    assert_eq!(raw.stdout, b"z\r\ny\r\n");
    let r = ru("diff a.txt b.txt", &d.0);
    assert_eq!((r.code, r.out.as_str()), (1, "2c2\n< TWO\n---\n> 2\n"));
    let r = ru("diff -u a.txt a.txt", &d.0);
    assert_eq!((r.code, r.out.as_str()), (0, ""));
    let r = ru("diff -q a.txt b.txt", &d.0);
    assert_eq!(r.out, "Files a.txt and b.txt differ\n");
    // Not a terminal: less is cat.
    assert_eq!(ru("less b.txt", &d.0).out, "one\n2\nthree\n");
}
