//! Differential tests of the core command set against GNU coreutils (Unix only).
#![cfg(unix)]

mod common;
use common::*;

#[test]
fn ls_plain_and_long() {
    let fx = Fx::standard();
    for args in [
        &[][..],
        &["-1"],
        &["-l"],
        &["-la"],
        &["-lA"],
        &["-a"],
        &["-A"],
        &["-lh"],
        &["-lh", "--si"],
        &["-lS"],
        &["-lt"],
        &["-ltr"],
        &["-lSr"],
        &["-r"],
        &["-X"],
        &["-v"],
        &["-U"],
        &["-F"],
        &["-p"],
        &["-i"],
        &["-s"],
        &["-ls"],
        &["-lis"],
        &["-lsh"],
        &["-n", "-l"],
        &["-lg"],
        &["-lo"],
        &["-lG"],
        &["--group-directories-first"],
        &["-l", "--time-style=long-iso"],
        &["-l", "--time-style=iso"],
        &["-l", "--full-time"],
        &["-l", "--time-style=+%Y/%m/%d"],
        &["-lu"],
        &["-lc"],
        &["-B"],
        &["-I", "*.txt"],
        &["--hide=*.txt"],
        &["-d"],
        &["-d", "sub", "."],
        &["-ld", "sub", "a.txt"],
        &["a.txt"],
        &["-l", "a.txt", "B.txt"],
        &["sub"],
        &["sub", "empty"],
        &["-R"],
        &["-lR"],
        &["-R", "sub"],
        &["-L"],
        &["-lL"],
        &["-l", "sublink"],
        &["sublink"],
        &["sublink/"],
        &["-H", "-l", "sublink"],
        &["-d", "*"],
    ] {
        same(&fx, "ls", args);
    }
}

#[test]
fn ls_errors_and_status() {
    let fx = Fx::standard();
    let e = same_err(&fx, "ls", &["nonexistent"]);
    assert_eq!(e.code, 2);
    same_err(&fx, "ls", &["nonexistent", "a.txt", "sub"]);
    same_err(&fx, "ls", &["-z"]);
    same_err(&fx, "ls", &["--color=sometimes"]);
    same_err(&fx, "ls", &["a.txt", "nonexistent", "-l"]);
}

#[test]
fn ls_columns_and_commas() {
    let fx = Fx::standard();
    for cols in ["20", "40", "60", "80", "120", "1"] {
        for flag in ["-C", "-x", "-m", "-Cs", "-xF", "-Ci"] {
            let r = Run::new(&fx.dir).env("COLUMNS", cols);
            same_run(r, "ls", &[flag]);
        }
    }
    let r = Run::new(&fx.dir).env("COLUMNS", "50");
    same_run(r, "ls", &["-C", "-a", "sub"]);
    let r = Run::new(&fx.dir);
    same_run(r, "ls", &["-w", "30", "-C"]);
}

#[test]
fn ls_quoting() {
    let fx = Fx::new();
    for n in [
        "plain", "a b", "it's", "q\"u", "a=b", "#h", "~t", "a#b", "x;y", "a\\b", "p(a)", "dollar$",
    ] {
        fx.file(n, "");
    }
    for style in [
        "literal",
        "shell",
        "shell-always",
        "shell-escape",
        "shell-escape-always",
        "c",
        "escape",
    ] {
        let arg = format!("--quoting-style={style}");
        same(&fx, "ls", &[&arg]);
        same(&fx, "ls", &["-l", &arg]);
        for cols in ["40", "60", "100"] {
            same_run(Run::new(&fx.dir).env("COLUMNS", cols), "ls", &["-C", &arg]);
            same_run(Run::new(&fx.dir).env("COLUMNS", cols), "ls", &["-x", &arg]);
        }
    }
    same(&fx, "ls", &["-Q"]);
    same(&fx, "ls", &["-b"]);
    same(&fx, "ls", &["-N"]);
    same(&fx, "ls", &["-F", "--quoting-style=shell-escape"]);
    // Control characters: one entry per line and long format do not depend on column widths.
    fx.file("tab\there", "")
        .file("new\nline", "")
        .file("bell\x07", "");
    for style in [
        "literal",
        "shell",
        "shell-escape",
        "shell-escape-always",
        "c",
        "escape",
    ] {
        let arg = format!("--quoting-style={style}");
        same(&fx, "ls", &[&arg]);
        same(&fx, "ls", &["-l", &arg]);
    }
    same(&fx, "ls", &["-q"]);
    same(&fx, "ls", &["-b"]);
    same(&fx, "ls", &["-Q"]);
}

#[test]
fn ls_colors() {
    let fx = Fx::standard();
    fx.file("pic.png", "")
        .file("arc.tar", "")
        .file("ARC.TAR", "")
        .file("script.sh", "");
    #[cfg(unix)]
    fx.chmod("script.sh", 0o4755)
        .dir("tmp")
        .chmod("tmp", 0o1777)
        .dir("ww")
        .chmod("ww", 0o777)
        .dir("st")
        .chmod("st", 0o1755);
    for args in [
        &["--color=always"][..],
        &["--color=always", "-l"],
        &["--color=always", "-F"],
        &["--color=always", "-R"],
        &["--color=always", "-d", "sub", "lnk", "orphan"],
        &["--color=always", "-C"],
        &["--color=always", "-m"],
    ] {
        same_run(
            Run::new(&fx.dir).env("TERM", "xterm").env("COLUMNS", "50"),
            "ls",
            args,
        );
        // Without a usable TERM and without LS_COLORS there is no palette at all.
        same(&fx, "ls", args);
    }
    let palettes = [
        "di=01;34:ln=01;36:*.png=35:*.tar=01;31:ex=01;32",
        "rs=0:di=01;34:ln=target:or=40;31;01:mi=01;05;37;41:*.txt=32:su=37;41:sg=30;43:tw=30;42:ow=34;42:st=37;44",
        "no=00:fi=00:di=1;34:*.TXT=33",
        "di=:ex=",
        "",
    ];
    for p in palettes {
        for args in [&["--color=always", "-l"][..], &["--color=always"]] {
            same_run(
                Run::new(&fx.dir).env("LS_COLORS", p).env("TERM", "xterm"),
                "ls",
                args,
            );
        }
    }
    // auto: stdout is a pipe, so no colour; NO_COLOR and never agree.
    same(&fx, "ls", &["--color=auto"]);
    same(&fx, "ls", &["--color=never", "-l"]);
    same(&fx, "ls", &["--color"]);
}

#[test]
fn ls_dev_nodes_and_pipes() {
    let fx = Fx::new();
    fx.file("f", "x");
    same(&fx, "ls", &["-l", "/dev/null"]);
    same(&fx, "ls", &["-ld", "/"]);
}

#[test]
fn cat_variants() {
    let fx = Fx::standard();
    fx.file("blank.txt", "a\n\n\n\nb\n\n")
        .file("ctl.bin", "tab\there\x01\x7f\u{e9}\r\nend");
    let files = ["a.txt", "blank.txt", "ctl.bin", "B.txt"];
    for f in files {
        for flag in [
            "-n", "-b", "-s", "-E", "-T", "-v", "-A", "-e", "-t", "-ns", "-bs", "-nE",
        ] {
            same(&fx, "cat", &[flag, f]);
        }
    }
    same(&fx, "cat", &["a.txt", "B.txt"]);
    same(&fx, "cat", &["-n", "a.txt", "B.txt", "blank.txt"]);
    same(&fx, "cat", &["-s", "blank.txt", "blank.txt"]);
    same_err(&fx, "cat", &["a.txt", "nonexistent", "B.txt"]);
    same_err(&fx, "cat", &["sub"]);
    same_stdin(&fx, "cat", &[], "from stdin\nline2");
    same_stdin(&fx, "cat", &["a.txt", "-", "B.txt"], "mid\n");
    same_stdin(&fx, "cat", &["-n", "-"], "x\ny\n");
    same_err(&fx, "cat", &["-z"]);
    same(&fx, "cat", &["big.bin"]);
}

#[test]
fn head_variants() {
    let fx = Fx::standard();
    fx.file(
        "n.txt",
        &(1..=30).map(|i| format!("line {i}\n")).collect::<String>(),
    );
    fx.file("nonl.txt", "one\ntwo\nthree");
    for args in [
        &["n.txt"][..],
        &["-n", "3", "n.txt"],
        &["-n3", "n.txt"],
        &["-3", "n.txt"],
        &["-n", "0", "n.txt"],
        &["-n", "-27", "n.txt"],
        &["-n", "100", "n.txt"],
        &["-c", "10", "n.txt"],
        &["-c", "-100", "n.txt"],
        &["-c", "1K", "n.txt"],
        &["-n", "2", "nonl.txt"],
        &["-n", "-1", "nonl.txt"],
        &["-n", "2", "a.txt", "B.txt"],
        &["-q", "-n", "1", "a.txt", "B.txt"],
        &["-v", "-n", "1", "a.txt"],
        &["-n", "1", "a.txt", "nonexistent", "B.txt"],
        &["--lines=2", "n.txt"],
        &["--bytes=4", "n.txt"],
    ] {
        same_err(&fx, "head", args);
    }
    same_stdin(&fx, "head", &["-n", "2"], "a\nb\nc\n");
    same_stdin(&fx, "head", &["-n", "2", "-", "a.txt"], "a\nb\nc\n");
    same_err(&fx, "head", &["-n", "x", "a.txt"]);
}

#[test]
fn tail_variants() {
    let fx = Fx::standard();
    fx.file(
        "n.txt",
        &(1..=30).map(|i| format!("line {i}\n")).collect::<String>(),
    );
    fx.file("nonl.txt", "one\ntwo\nthree");
    for args in [
        &["n.txt"][..],
        &["-n", "3", "n.txt"],
        &["-n3", "n.txt"],
        &["-3", "n.txt"],
        &["-n", "0", "n.txt"],
        &["-n", "+28", "n.txt"],
        &["-n", "+1", "n.txt"],
        &["-n", "+100", "n.txt"],
        &["-n", "100", "n.txt"],
        &["-c", "10", "n.txt"],
        &["-c", "+10", "n.txt"],
        &["-c", "1K", "n.txt"],
        &["-n", "2", "nonl.txt"],
        &["-n", "1", "nonl.txt"],
        &["-n", "+2", "nonl.txt"],
        &["-n", "1", "a.txt", "B.txt"],
        &["-q", "-n", "1", "a.txt", "B.txt"],
        &["-v", "-n", "1", "a.txt"],
        &["-n", "1", "a.txt", "nonexistent", "B.txt"],
        &["--lines=2", "n.txt"],
        &["--bytes=4", "n.txt"],
        &["big.bin", "-c", "3"],
    ] {
        same_err(&fx, "tail", args);
    }
    same_stdin(&fx, "tail", &["-n", "2"], "a\nb\nc\n");
    same_stdin(&fx, "tail", &["-n", "+2"], "a\nb\nc");
    same_stdin(&fx, "tail", &["-c", "3"], "abcdef");
}

#[test]
fn wc_variants() {
    let fx = Fx::standard();
    fx.file("wide.txt", "caf\u{e9} cr\u{e8}me\n\ttab\n")
        .file("empty0", "");
    for f in [
        &["a.txt"][..],
        &["-l", "a.txt"],
        &["-w", "a.txt"],
        &["-c", "a.txt"],
        &["-m", "a.txt"],
        &["-L", "wide.txt"],
        &["-lw", "a.txt"],
        &["-lc", "a.txt", "B.txt"],
        &["a.txt", "B.txt", "big.bin"],
        &["empty0"],
        &["-l", "a.txt", "a.txt"],
        &["-wl", "wide.txt", "a.txt"],
        &["-L", "a.txt", "big.bin"],
    ] {
        same_err(&fx, "wc", f);
    }
    same_err(&fx, "wc", &["a.txt", "nonexistent"]);
    same_err(&fx, "wc", &["sub"]);
    same_err(&fx, "wc", &["sub", "a.txt"]);
    same_stdin(&fx, "wc", &[], "one two\nthree\n");
    same_stdin(&fx, "wc", &["-l"], "one two\nthree\n");
    same_stdin(&fx, "wc", &["-lw"], "one two\nthree\n");
    same_stdin(&fx, "wc", &["-c", "-"], "abc");
    same_stdin(&fx, "wc", &["a.txt", "-"], "abc");
}

#[test]
fn pwd_echo_true_false() {
    let fx = Fx::standard();
    same(&fx, "pwd", &[]);
    same(&fx, "pwd", &["-P"]);
    for args in [
        &["hello", "world"][..],
        &[],
        &["-n", "x"],
        &["-e", "a\\tb\\nc"],
        &["-e", "a\\\\b"],
        &["-e", "\\x41\\0101"],
        &["-e", "stop\\cnot"],
        &["-ne", "x\\n"],
        &["-E", "a\\nb"],
        &["-neE", "a\\tb"],
        &["-e", "\\q\\x"],
        &["-x", "y"],
        &["--", "-n"],
        &["-n", "-e", "x"],
        &["a", "-n"],
        &["", "x"],
        &["-e", "\\a\\b\\f\\r\\v\\e"],
    ] {
        same(&fx, "echo", args);
    }
    assert_eq!(same(&fx, "true", &[]).code, 0);
    assert_eq!(same(&fx, "false", &[]).code, 1);
}

#[test]
fn basename_dirname_realpath() {
    let fx = Fx::standard();
    for args in [
        &["/usr/bin/sort"][..],
        &["/usr/bin/"],
        &["/"],
        &["//"],
        &["a"],
        &["a/b/c.txt", ".txt"],
        &["c.txt", "c.txt"],
        &["x.tar.gz", ".gz"],
        &["-a", "a/b", "c/d"],
        &["-s", ".x", "a.x", "b.x"],
        &["-z", "a/b"],
        &[""],
        &["a//"],
        &["--suffix=.c", "x.c"],
    ] {
        same_err(&fx, "basename", args);
    }
    same_err(&fx, "basename", &[]);
    for args in [
        &["/usr/bin/sort"][..],
        &["/usr/bin/"],
        &["/"],
        &["a"],
        &["a/b"],
        &["a//b//"],
        &["/a"],
        &["a/b", "c/d/e", "f"],
        &["-z", "a/b"],
        &[""],
        &["."],
        &["..."],
        &["///"],
    ] {
        same_err(&fx, "dirname", args);
    }
    same_err(&fx, "dirname", &[]);
    // realpath prints absolute paths: compare relative to the fixture dir.
    let base = fx.dir.to_string_lossy().into_owned();
    for args in [
        &["a.txt"][..],
        &["lnk"],
        &["sublink/deep"],
        &["sub/../a.txt"],
        &["./sub/./deep/.."],
        &["nonexistent"],
        &["-m", "nonexistent/x/../y"],
        &["-e", "nonexistent"],
        &["-e", "lnk"],
        &["-s", "lnk"],
        &["-s", "sublink/../a.txt"],
        &["orphan"],
        &["-m", "orphan"],
        &["-e", "orphan"],
        &["nonexistent/x"],
        &["a.txt/x"],
        &["-q", "nonexistent/x"],
        &["lnk", "sub"],
        &["--relative-to=sub", "sub/deep/z.txt"],
        &["--relative-to=sub", "a.txt"],
        &["--relative-to=.", "."],
        &["-z", "a.txt"],
    ] {
        let g = Run::new(&fx.dir).gnu("realpath", args);
        let o = Run::new(&fx.dir).ours("realpath", args);
        assert_eq!(
            o.text().replace(&base, "@"),
            g.text().replace(&base, "@"),
            "realpath {args:?}"
        );
        assert_eq!(
            o.err.replace(&base, "@"),
            g.err.replace(&base, "@"),
            "realpath stderr {args:?}"
        );
        assert_eq!(o.code, g.code, "realpath status {args:?}");
    }
}

#[test]
fn seq_variants() {
    let fx = Fx::new();
    for args in [
        &["5"][..],
        &["2", "5"],
        &["1", "2", "10"],
        &["10", "-3", "1"],
        &["0.5", "0.5", "3"],
        &["1", "0.25", "2"],
        &["-w", "8", "11"],
        &["-w", "1", "2", "10"],
        &["-s", ",", "4"],
        &["-s", ", ", "-w", "3", "10"],
        &["3", "1"],
        &["-1", "1"],
        &["-3", "-1"],
        &["1.5", "4"],
        &["-f", "%.2f", "3"],
        &["-f", "x%gy", "2"],
        &["-f", "%03.0f", "3", "5"],
        &["0"],
        &["1", "1", "1"],
        &["2", "0", "5"],
        &["x"],
        &[],
        &["1", "2", "3", "4"],
        &["-w", "-5", "5"],
    ] {
        same_err(&fx, "seq", args);
    }
}

#[test]
fn sleep_env_which() {
    let fx = Fx::new();
    same_err(&fx, "sleep", &["0.01"]);
    same_err(&fx, "sleep", &["0.01s", "0"]);
    same_err(&fx, "sleep", &["abc"]);
    same_err(&fx, "sleep", &[]);
    same_err(&fx, "sleep", &["-1"]);
    same(&fx, "env", &["-i", "A=1", "B=two"]);
    same(&fx, "env", &["-i", "A=1", "B=two", "-0"]);
    same(&fx, "env", &["-i", "-u", "A", "A=1", "B=2"]);
    same(&fx, "env", &["-i", "A=1", "echo", "hi", "there"]);
    same_err(&fx, "env", &["-i", "nonexistent-cmd-xyz"]);
    same(&fx, "env", &["-i", "A=1", "false"]);
    // which: controlled PATH with two executables of the same name.
    fx.file("bin1/tool", "#!/bin/sh\n")
        .file("bin2/tool", "#!/bin/sh\n")
        .file("bin2/other", "#!/bin/sh\n")
        .file("bin2/noexec", "x");
    #[cfg(unix)]
    fx.chmod("bin1/tool", 0o755)
        .chmod("bin2/tool", 0o755)
        .chmod("bin2/other", 0o755);
    let base = fx.dir.to_string_lossy().into_owned();
    let path = format!("{base}/bin1:{base}/bin2");
    for args in [
        &["tool"][..],
        &["-a", "tool"],
        &["other"],
        &["noexec"],
        &["missing"],
        &["tool", "missing", "other"],
        &["-s", "tool"],
        &["./bin1/tool"],
        &[],
    ] {
        let g = Run::new(&fx.dir).env("PATH", &path).gnu("which", args);
        let o = Run::new(&fx.dir).env("PATH", &path).ours("which", args);
        assert_eq!(o.text(), g.text(), "which {args:?}");
        assert_eq!(o.code, g.code, "which status {args:?}");
    }
}

#[test]
fn yes_stops_on_closed_pipe() {
    use std::io::Read;
    let mut child = std::process::Command::new(BIN)
        .args(["yes", "ab", "cd"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut buf = [0u8; 4096];
    let mut out = child.stdout.take().unwrap();
    out.read_exact(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf).starts_with("ab cd\nab cd\n"));
    drop(out);
    let status = child.wait().unwrap();
    assert!(!status.success() || status.code() == Some(1) || status.code().is_none());
}

#[test]
fn touch_mkdir_scenarios() {
    scenario(
        Fx::standard,
        &[
            &["touch", "new1", "new2"],
            &["touch", "-d", "@1000000000", "new3"],
            &["touch", "-d", "2001-02-03 04:05:06", "new4"],
            &["touch", "-t", "200101020304.05", "new5"],
            &["touch", "-t", "0102030405", "new6"],
            &["touch", "-r", "a.txt", "ref1"],
            &["touch", "-c", "nope"],
            &["touch", "-a", "-d", "@5", "a.txt"],
            &["touch", "-m", "-d", "@7", "B.txt"],
            &["touch", "-d", "bogus", "x"],
            &["touch", "sub", "empty"],
            &["touch"],
            &["touch", "nodir/file"],
            &["mkdir", "d1"],
            &["mkdir", "d1"],
            &["mkdir", "-p", "d1"],
            &["mkdir", "-p", "x/y/z"],
            &["mkdir", "-pv", "p/q/r", "p/q/s"],
            &["mkdir", "-v", "vv"],
            &["mkdir", "nodir2/sub"],
            &["mkdir", "-m", "700", "private"],
            &["mkdir", "-m", "zzz", "badmode"],
            &["mkdir", "a.txt"],
            &["mkdir", "-p", "a.txt/x"],
            &["mkdir"],
        ],
    );
}

#[test]
fn rm_scenarios() {
    scenario(
        Fx::standard,
        &[
            &["rm", "c"],
            &["rm", "nonexistent"],
            &["rm", "-f", "nonexistent"],
            &["rm", "sub"],
            &["rm", "-d", "empty"],
            &["rm", "-d", "sub"],
            &["rm", "-v", "B.txt"],
            &["rm", "-r", "sub"],
            &["rm", "-rv", "empty"],
            &["rm", "-rf", "nonexistent", "a.txt"],
            &["rm", "-rf", "lnk", "orphan"],
            &["rm", "-r", "sublink"],
            &["rm", "."],
            &["rm", "-r", "."],
            &["rm", ".."],
            &["rm", "-r", "/"],
            &["rm"],
            &["rm", "-f"],
        ],
    );
    scenario_in(
        Fx::standard,
        &[
            &["rm", "-i", "a.txt", "B.txt", "c"],
            &["rm", "-ir", "sub"],
            &["rm", "-i", "nonexistent"],
        ],
        &["y\nn\ny\n", "y\ny\nn\ny\ny\ny\ny\n", ""],
    );
}

#[test]
fn cp_scenarios() {
    scenario(
        Fx::standard,
        &[
            &["cp", "a.txt", "copy.txt"],
            &["cp", "a.txt", "copy.txt"],
            &["cp", "a.txt", "empty"],
            &["cp", "a.txt", "B.txt", "empty"],
            &["cp", "a.txt", "B.txt", "c"],
            &["cp", "a.txt", "a.txt"],
            &["cp", "a.txt", "lnk"],
            &["cp", "sub", "dircopy"],
            &["cp", "-r", "sub", "dircopy"],
            &["cp", "-r", "sub", "dircopy"],
            &["cp", "-r", "sub", "empty"],
            &["cp", "-R", "sub/deep", "deepcopy"],
            &["cp", "-v", "a.txt", "v1.txt"],
            &["cp", "-rv", "sub/deep", "v2"],
            &["cp", "--update=none", "a.txt", "B.txt"],
            &["cp", "--update", "a.txt", "B.txt"],
            &["cp", "-p", "a.txt", "pres.txt"],
            &["cp", "-a", "sub", "arch"],
            &["cp", "-a", "lnk", "lnkcopy"],
            &["cp", "-r", "lnk", "lnkcopy2"],
            &["cp", "-rL", "sublink", "deref"],
            &["cp", "-T", "a.txt", "tdest"],
            &["cp", "-t", "empty", "c", "B.txt"],
            &["cp", "nonexistent", "x"],
            &["cp", "a.txt"],
            &["cp"],
            &["cp", "-u", "a.txt", "B.txt"],
            &["cp", "-f", "a.txt", "B.txt"],
            &["cp", "-r", "sub/", "slash"],
            &["cp", "-r", "sub/.", "dot"],
            &["cp", "-rT", "sub", "tdir"],
        ],
    );
    scenario_in(
        Fx::standard,
        &[
            &["cp", "-i", "a.txt", "B.txt"],
            &["cp", "-i", "a.txt", "c"],
            &["cp", "-iv", "a.txt", "B.txt"],
        ],
        &["n\n", "y\n", "yes\n"],
    );
}

#[test]
fn mv_scenarios() {
    scenario(
        Fx::standard,
        &[
            &["mv", "c", "renamed"],
            &["mv", "a.txt", "empty"],
            &["mv", "renamed", "B.txt", "empty"],
            &["mv", "nonexistent", "x"],
            &["mv", "B.txt", "B.txt"],
            &["mv", "empty", "emptier"],
            &["mv", "sub", "emptier"],
            &["mv", "sub", "sub/deep"],
            &["mv", "-v", "sp ace.txt", "spaced"],
            &["mv", "-n", "big.bin", "lnk"],
            &["mv", "-T", "lnk", "linkmoved"],
            &["mv", "orphan", "sublink"],
            &["mv", "-t", "emptier", "run.sh"],
            &["mv", "emptier"],
            &["mv", "a", "b", "c"],
            &["mv"],
            &["mv", "emptier", "lnkmoved"],
            &["mv", "-f", "linkmoved", "lnkmoved"],
        ],
    );
    scenario_in(
        Fx::standard,
        &[
            &["mv", "-i", "a.txt", "B.txt"],
            &["mv", "-i", "c", "big.bin"],
            &["mv", "-iv", "sp ace.txt", "run.sh"],
        ],
        &["n\n", "y\n", "y\n"],
    );
}

#[test]
fn cp_directory_into_itself() {
    // Which entries get copied before the walk meets the new directory depends on inode
    // order (also for GNU), so only the error and the status are compared.
    let (a, b) = (Fx::standard(), Fx::standard());
    for args in [
        &["-r", "sub", "sub/inside"][..],
        &["-r", "sub", "sub/inside"],
        &["-r", "sub", "sub/deep"],
    ] {
        let g = Run::new(&a.dir).gnu("cp", args);
        let o = Run::new(&b.dir).ours("cp", args);
        assert_eq!(o.err, g.err, "{args:?}");
        assert_eq!(o.code, g.code, "{args:?}");
    }
    assert!(b.path("sub/inside").is_dir());
    assert!(!b.path("sub/inside/inside").exists());
}
