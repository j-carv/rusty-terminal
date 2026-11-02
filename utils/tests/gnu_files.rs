//! Differential tests of find, xargs, du, df, ln, stat, date (and tree, by expected output).
#![cfg(unix)]

mod common;
use common::*;

fn sorted_lines(r: &Res) -> Vec<String> {
    let mut v: Vec<String> = r.text().lines().map(String::from).collect();
    v.sort();
    v
}

#[test]
fn find_tests_and_operators() {
    let fx = Fx::standard();
    for args in [
        &[][..],
        &["."],
        &["sub"],
        &["sub/"],
        &["sub", "empty", "a.txt"],
        &[".", "-name", "*.txt"],
        &[".", "-name", "*.TXT"],
        &[".", "-iname", "*.TXT"],
        &[".", "-name", "b*"],
        &[".", "-name", "[ab]*"],
        &[".", "-name", "sub"],
        &["sub", "-name", "sub"],
        &[".", "-type", "f"],
        &[".", "-type", "d"],
        &[".", "-type", "l"],
        &[".", "-type", "f,d"],
        &[".", "-maxdepth", "1"],
        &[".", "-maxdepth", "0"],
        &[".", "-mindepth", "1", "-maxdepth", "1"],
        &[".", "-mindepth", "2"],
        &[".", "-path", "./sub/*"],
        &[".", "-path", "*deep*"],
        &[".", "-ipath", "*DEEP*"],
        &[".", "-not", "-name", "*.txt"],
        &[".", "!", "-type", "d"],
        &[".", "-name", "*.txt", "-o", "-name", "*.rs"],
        &[".", "-name", "*.txt", "-a", "-type", "f"],
        &[
            ".", "(", "-name", "*.txt", "-o", "-name", "*.log", ")", "-type", "f",
        ],
        &[".", "-type", "f", "-name", "*.txt", "-o", "-type", "d"],
        &[".", "-size", "+1k"],
        &[".", "-size", "-1"],
        &[".", "-size", "5000c"],
        &[".", "-size", "+4999c", "-size", "-5001c"],
        &[".", "-size", "0"],
        &[".", "-size", "+1M"],
        &[".", "-empty"],
        &[".", "-type", "f", "-empty"],
        &[".", "-newer", "a.txt"],
        &[".", "-newer", "run.sh"],
        &[".", "-mtime", "+30"],
        &[".", "-mtime", "-1"],
        &[".", "-mtime", "0"],
        &[".", "-mmin", "+5"],
        &[".", "-mmin", "-5"],
        &[".", "-atime", "+30"],
        &[".", "-ctime", "-1"],
        &[".", "-regex", ".*\\.txt"],
        &[".", "-regex", "./sub/.*"],
        &[".", "-iregex", ".*B\\.TXT"],
        &[".", "-perm", "755"],
        &[".", "-perm", "-100"],
        &[".", "-perm", "/111"],
        &[".", "-perm", "-644", "-type", "f"],
        &[".", "-links", "1", "-type", "f"],
        &["-L", ".", "-name", "sublink", "-type", "d"],
        &["-L", "sublink"],
        &["sublink"],
        &["sublink/"],
        &["-H", "sublink"],
        &[".", "-name", "deep", "-prune", "-o", "-print"],
        &[
            ".", "-path", "./sub", "-prune", "-o", "-type", "f", "-print",
        ],
        &[".", "-true"],
        &[".", "-false"],
        &[".", "-name", "*.txt", "-print", "-quit"],
        &[".", "-depth"],
        &[".", "-depth", "-name", "*.log"],
        &[".", "-print", "-name", "a.txt"],
        &[".", "-name", "a.txt", "-print", "-print"],
        &[
            ".",
            "-name",
            "a.txt",
            "-printf",
            "%p|%f|%h|%P|%s|%y|%m|%d\\n",
        ],
        &["sub", "-type", "f", "-printf", "%P\\n"],
        &[
            ".",
            "-maxdepth",
            "1",
            "-type",
            "f",
            "-name",
            "*.txt",
            "-print0",
        ],
        &["nonexistent"],
        &[".", "nonexistent"],
        &[".", "-name"],
        &[".", "-bogus"],
        &[".", "-type", "z"],
        &[".", "(", "-name", "a"],
        &[".", "-name", "a", ")"],
        &[".", "-size", "x"],
        &[".", "-maxdepth", "x"],
        &[".", "-exec"],
        &[".", "-exec", "echo", "{}"],
        &["a.txt", ".", "-name", "x"],
    ] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("find", args),
            Run::new(&fx.dir).ours("find", args),
        );
        // -print0 output has no newlines: compare as NUL separated records.
        let norm = |r: &Res| {
            let mut v: Vec<String> = r.text().split(['\n', '\0']).map(String::from).collect();
            v.sort();
            v
        };
        assert_eq!(norm(&o), norm(&g), "find {args:?}");
        assert_eq!(
            o.err.lines().next(),
            g.err.lines().next(),
            "stderr of find {args:?}"
        );
        assert_eq!(o.code, g.code, "status of find {args:?}");
    }
}

#[test]
fn find_order_matches_gnu_on_small_trees() {
    let fx = Fx::standard();
    for args in [
        &["."][..],
        &["sub"],
        &[".", "-type", "f"],
        &[".", "-depth"],
        &[".", "-name", "*.txt"],
    ] {
        same(&fx, "find", args);
    }
}

#[test]
fn find_exec_and_delete() {
    let fx = Fx::standard();
    for args in [
        &[".", "-name", "*.txt", "-exec", "echo", "got", "{}", ";"][..],
        &[".", "-name", "*.txt", "-exec", "echo", "{}", "+"],
        &[".", "-name", "a.txt", "-exec", "cat", "{}", ";"],
        &[".", "-name", "*.txt", "-exec", "cat", "{}", "+"],
        &[
            ".", "-type", "f", "-name", "*.log", "-exec", "wc", "-c", "{}", ";",
        ],
        &[".", "-name", "a.txt", "-exec", "false", ";", "-print"],
        &[".", "-name", "a.txt", "-exec", "true", ";", "-print"],
        &[".", "-name", "a.txt", "-exec", "echo", "x{}y", ";"],
        &[".", "-name", "*.txt", "-exec", "echo", "-n", ";"],
        &[".", "-name", "nomatch", "-exec", "echo", "{}", "+"],
        &[
            ".",
            "-name",
            "a.txt",
            "-exec",
            "nonexistent-cmd-xyz",
            "{}",
            ";",
        ],
        &[
            ".", "-name", "*.rs", "-o", "-name", "*.log", "-exec", "echo", "{}", ";",
        ],
    ] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("find", args),
            Run::new(&fx.dir).ours("find", args),
        );
        assert_eq!(sorted_lines(&o), sorted_lines(&g), "find {args:?}");
        assert_eq!(o.code, g.code, "status of find {args:?}");
    }
    scenario(
        Fx::standard,
        &[
            &["find", ".", "-name", "*.log", "-delete"],
            &["find", ".", "-type", "d", "-empty", "-delete"],
            &["find", "sub", "-delete"],
            &[
                "find", ".", "-name", "*.txt", "-type", "f", "-delete", "-print",
            ],
            &["find", "nonexistent", "-delete"],
        ],
    );
}

#[test]
fn xargs_variants() {
    let fx = Fx::standard();
    let words = "alpha beta\ngamma  delta\n\nepsilon\n";
    for args in [
        &[][..],
        &["echo"],
        &["-n", "1", "echo"],
        &["-n", "2", "echo", "x"],
        &["-n", "3", "echo", "-n"],
        &["-L", "1", "echo"],
        &["-L", "2", "echo", "L:"],
        &["-I", "{}", "echo", "<{}>"],
        &["-I", "@", "echo", "[@]", "@"],
        &["-i", "echo", "<{}>"],
        &["-t", "echo", "hi"],
        &["-n", "2", "-t", "echo"],
        &["-s", "20", "echo"],
        &["-s", "30", "echo", "prefix"],
        &["-E", "gamma", "echo"],
        &["-r", "echo", "z"],
        &["echo", "a", "b"],
        &["--", "echo", "-x"],
        &["printf", "%s;"],
        &["-n", "x", "echo"],
        &["-n", "0", "echo"],
        &["nonexistent-cmd-xyz"],
        &["false"],
        &["sh", "-c", "exit 255", "x"],
        &["sh", "-c", "exit 3", "x"],
        &["-n", "1", "sh", "-c", "test \"$1\" != beta", "x"],
        &["-n", "1", "sh", "-c", "exit 255", "x"],
    ] {
        let r = Run::new(&fx.dir).stdin(words.as_bytes());
        let (g, o) = (r.gnu("xargs", args), r.ours("xargs", args));
        assert_eq!(o.text(), g.text(), "stdout of xargs {args:?}");
        assert_eq!(o.err, g.err, "stderr of xargs {args:?}");
        assert_eq!(o.code, g.code, "status of xargs {args:?}");
    }
    for (input, args) in [
        ("a b c", &["-0"][..]),
        ("a\0b c\0d\n\0", &["-0", "-n", "1", "echo"]),
        ("a,b,c,", &["-d", ","]),
        ("a,b\nc,d", &["-d", ",", "-n", "2"]),
        ("'quoted arg' \"double q\" back\\ slash\n", &[]),
        ("it's\n", &[]),
        ("\"unterminated\n", &[]),
        ("", &[]),
        ("", &["-r"]),
        ("  \n  ", &["echo", "x"]),
        ("a\nb\n", &["-I", "{}", "echo", "{}{}"]),
        ("  lead\n", &["-I", "{}", "echo", "[{}]"]),
        ("x y z\n", &["-n", "2", "echo", "-e", "pre"]),
    ] {
        let r = Run::new(&fx.dir).stdin(input.as_bytes());
        let (g, o) = (r.gnu("xargs", args), r.ours("xargs", args));
        assert_eq!(o.text(), g.text(), "stdout of xargs {args:?} on {input:?}");
        assert_eq!(o.err, g.err, "stderr of xargs {args:?} on {input:?}");
        assert_eq!(o.code, g.code, "status of xargs {args:?} on {input:?}");
    }
    // Piped from find, the classic combination.
    same_stdin(
        &fx,
        "xargs",
        &["-n", "1", "-I", "{}", "echo", "file:{}"],
        "one\ntwo\n",
    );
}

#[test]
fn du_variants() {
    let fx = Fx::standard();
    fx.file("sub/big", &"y".repeat(100_000));
    #[cfg(unix)]
    {
        fx.link("big.bin", "hard-no"); // symlinks count as themselves
        std::fs::hard_link(fx.path("a.txt"), fx.path("sub/a.hard")).unwrap();
    }
    for args in [
        &[][..],
        &["."],
        &["sub"],
        &["-a"],
        &["-a", "sub"],
        &["-s"],
        &["-s", "sub", "empty", "a.txt"],
        &["-sh"],
        &["-h"],
        &["-ah", "sub"],
        &["-b"],
        &["-ab", "sub"],
        &["--apparent-size"],
        &["-k"],
        &["-m"],
        &["-d", "0"],
        &["-d", "1"],
        &["--max-depth=1", "-h"],
        &["-c", "sub", "empty"],
        &["-sc", "sub", "a.txt"],
        &["-S"],
        &["-B", "1K", "sub"],
        &["-B", "4096", "sub"],
        &["--si", "sub"],
        &["-L", "sublink"],
        &["sublink"],
        &["-x", "."],
        &["a.txt", "a.txt"],
        &["a.txt", "sub/a.hard"],
        &["nonexistent"],
        &["-d", "x"],
        &["-B", "zz", "."],
        &["empty"],
        &["-0", "sub"],
    ] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("du", args),
            Run::new(&fx.dir).ours("du", args),
        );
        let norm = |r: &Res| {
            let mut v: Vec<String> = r.text().split(['\n', '\0']).map(String::from).collect();
            v.sort();
            v
        };
        assert_eq!(norm(&o), norm(&g), "du {args:?}");
        assert_eq!(o.err, g.err, "stderr of du {args:?}");
        assert_eq!(o.code, g.code, "status of du {args:?}");
    }
}

/// Keeps the columns of `df` that do not change from one call to the next.
fn df_stable(r: &Res, cols: &[usize]) -> Vec<Vec<String>> {
    r.text()
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            cols.iter()
                .filter_map(|&i| f.get(i).map(|s| s.to_string()))
                .collect()
        })
        .collect()
}

#[test]
fn df_shape() {
    let fx = Fx::standard();
    let run = |args: &[&str]| {
        (
            Run::new(&fx.dir).gnu("df", args),
            Run::new(&fx.dir).ours("df", args),
        )
    };
    let (g, o) = run(&["-P", "."]);
    assert_eq!(df_stable(&o, &[0, 1, 5]), df_stable(&g, &[0, 1, 5]));
    assert_eq!(o.text().lines().next(), g.text().lines().next());
    let (g, o) = run(&["-P", ".", "/", "sub"]);
    assert_eq!(df_stable(&o, &[0, 1, 5]), df_stable(&g, &[0, 1, 5]));
    let (g, o) = run(&["."]);
    assert_eq!(o.text().lines().next(), g.text().lines().next());
    assert_eq!(df_stable(&o, &[0, 1, 5]), df_stable(&g, &[0, 1, 5]));
    let (g, o) = run(&["-h", "."]);
    assert_eq!(o.text().lines().next(), g.text().lines().next());
    let (g, o) = run(&["-T", "-P", "."]);
    assert_eq!(df_stable(&o, &[0, 1, 2, 6]), df_stable(&g, &[0, 1, 2, 6]));
    let (g, o) = run(&["-k", "."]);
    assert_eq!(df_stable(&o, &[0, 1, 5]), df_stable(&g, &[0, 1, 5]));
    let (g, o) = run(&["nonexistent"]);
    assert_eq!(o.err, g.err);
    assert_eq!(o.code, g.code);
    // Column alignment (widths) of the header row.
    let (g, o) = run(&["-P", "."]);
    let head = |r: &Res| r.text().lines().next().unwrap_or("").to_string();
    assert_eq!(head(&o), head(&g));
    // Without operands: some file systems are listed and `/` is one of them.
    let o = Run::new(&fx.dir).ours("df", &["-P"]);
    assert!(
        o.text().lines().skip(1).any(|l| l.ends_with(" /")),
        "{}",
        o.text()
    );
}

#[test]
fn ln_scenarios() {
    scenario(
        Fx::standard,
        &[
            &["ln", "a.txt", "hard"],
            &["ln", "a.txt", "hard"],
            &["ln", "-f", "B.txt", "hard"],
            &["ln", "-s", "a.txt", "soft"],
            &["ln", "-s", "nowhere", "dangling"],
            &["ln", "-sf", "B.txt", "soft"],
            &["ln", "-s", "a.txt", "sub"],
            &["ln", "a.txt", "c", "empty"],
            &["ln", "-s", "a.txt", "c", "empty"],
            &["ln", "-v", "a.txt", "verbose1"],
            &["ln", "-sv", "a.txt", "verbose2"],
            &["ln", "-T", "a.txt", "empty"],
            &["ln", "-t", "empty", "big.bin"],
            &["ln", "nonexistent", "x"],
            &["ln", "-s", "nonexistent", "y"],
            &["ln", "sub", "dirlink"],
            &["ln", "-s", "sub", "dirsym"],
            &["ln", "a.txt", "B.txt", "c"],
            &["ln", "-n", "-s", "a.txt", "sublink"],
            &["ln", "a.txt"],
            &["ln"],
            &["ln", "-s", "../a.txt", "sub/rel"],
            &["ln", "-sr", "a.txt", "sub/relative"],
        ],
    );
}

#[test]
fn stat_formats() {
    let fx = Fx::standard();
    for f in [
        "a.txt", "sub", "lnk", "orphan", "run.sh", "empty", "big.bin",
    ] {
        for fmt in [
            "%a",
            "%A",
            "%b",
            "%B",
            "%d",
            "%D",
            "%f",
            "%F",
            "%g",
            "%G",
            "%h",
            "%i",
            "%n",
            "%N",
            "%o",
            "%s",
            "%u",
            "%U",
            "%x",
            "%X",
            "%y",
            "%Y",
            "%a %A %s %n",
            "[%s] 100%%",
            "%t,%T",
            "%Z",
        ] {
            if matches!(fmt, "%Z") {
                continue; // ctime changes with every metadata update
            }
            same_err(&fx, "stat", &["-c", fmt, f]);
            same_err(&fx, "stat", &["-L", "-c", fmt, f]);
        }
    }
    same_err(
        &fx,
        "stat",
        &["-c", "%n %s", "a.txt", "B.txt", "nonexistent"],
    );
    same_err(&fx, "stat", &["nonexistent"]);
    same_err(&fx, "stat", &[]);
    same_err(&fx, "stat", &["--printf", "%n\\t%s\\n", "a.txt"]);
    same_err(&fx, "stat", &["--printf", "%n", "a.txt", "B.txt"]);
    // The default report: every line but the ones with the change and birth times.
    for f in ["a.txt", "sub", "lnk", "run.sh", "empty"] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("stat", &[f]),
            Run::new(&fx.dir).ours("stat", &[f]),
        );
        let keep = |r: &Res| {
            r.text()
                .lines()
                .filter(|l| !l.starts_with("Change:") && !l.starts_with(" Birth:"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(keep(&o), keep(&g), "stat {f}");
        assert_eq!(o.text().lines().count(), g.text().lines().count());
    }
}

#[test]
fn date_formats() {
    let fx = Fx::new();
    for args in [
        &["-d", "@0", "-u"][..],
        &["-d", "@1700000000", "-u", "+%Y-%m-%d %H:%M:%S"],
        &[
            "-d",
            "@1700000000",
            "+%A %a %B %b %h %C %y %e %d %j %k %H %l %I %M %S %p %P %Z %z %:z %::z %s %u %w %%",
        ],
        &[
            "-d",
            "@1700000000",
            "+%U %W %V %G %g %D %F %T %R %r %x %X %c",
        ],
        &[
            "-d",
            "@1700000000",
            "+%-d %_d %0e %-H %_H %^a %^B %#a %10Y %-m %5d|%-5d|%05d",
        ],
        &["-d", "@1700000000.5", "+%N %3N %s"],
        &["-d", "2020-02-03 04:05:06", "+%F %T"],
        &["-d", "2020-02-03T04:05:06Z", "+%F %T %Z"],
        &["-d", "2020-02-03T04:05:06+0100", "-u", "+%F %T"],
        &["-d", "2020-02-03 04:05:06 UTC", "+%s"],
        &["-d", "2020-02-03", "+%s"],
        &["-d", "2000-02-29 23:59:59", "+%A %j"],
        &["-d", "12/25/2021", "+%F"],
        &["-d", "2020-01-31 +1 month", "+%F"],
        &["-d", "2020-03-31 -1 month", "+%F"],
        &["-d", "2020-01-01 +1 day", "+%F"],
        &["-d", "2020-01-01 2 days ago", "+%F"],
        &["-d", "2020-01-01 10:30", "+%F %T"],
        &["-d", "2020-01-01 +90 minutes", "+%F %T"],
        &["-d", "2020-01-01 next week", "+%F"],
        &["-d", "@86400", "-I"],
        &["-d", "@86400", "-Idate"],
        &["-d", "@86400", "-Ihours"],
        &["-d", "@86400", "-Iminutes"],
        &["-d", "@86400", "-Iseconds"],
        &["-d", "@86400", "-Ins"],
        &["-d", "@86400", "--iso-8601=seconds"],
        &["-d", "@86400", "-R"],
        &["-d", "@86400", "--rfc-3339=date"],
        &["-d", "@86400", "--rfc-3339=seconds"],
        &["-d", "@86400", "--rfc-3339=ns"],
        &["-d", "@86400"],
        &["-u", "-d", "@86400"],
        &["-d", "garbage"],
        &["-d", "2020-13-45"],
        &["-d"],
        &["+%Y", "+%m"],
        &["bogus"],
        &["-I", "-R"],
        &["--rfc-3339=hours", "-d", "@0"],
        &["-Ibogus", "-d", "@0"],
        &["-d", "@-1", "-u", "+%F %T"],
        &["-d", "1969-12-31 23:59:59", "-u", "+%s"],
        &["-d", "@4102444800", "+%F %j %a"],
        &["-d", "@1700000000", "+%q"],
        &["-d", "@1700000000", "+x%%y%n%t|"],
    ] {
        same_err(&fx, "date", args);
    }
    // Relative words are compared by calendar day (the clock moves between the two runs).
    for w in [
        "yesterday",
        "tomorrow",
        "today",
        "now",
        "1 day ago",
        "next month",
        "last year",
        "3 weeks",
    ] {
        same_err(&fx, "date", &["-d", w, "+%F"]);
    }
    same_err(&fx, "date", &["-r", "a.txt"]);
    fx.file("a.txt", "x").mtime("a.txt", 1_500_000_000);
    same_err(&fx, "date", &["-r", "a.txt", "+%F %T"]);
    same_err(&fx, "date", &["-r", "nonexistent"]);
    // Time zones: a fixed offset or UTC.
    for tz in ["UTC", "UTC0"] {
        same_run(
            Run::new(&fx.dir).env("TZ", tz),
            "date",
            &["-d", "@1700000000", "+%F %T %Z %z"],
        );
    }
    same_run(
        Run::new(&fx.dir).env("TZ", "America/New_York"),
        "date",
        &["-d", "@1700000000", "+%F %T %z"],
    );
    same_run(
        Run::new(&fx.dir).env("TZ", "America/New_York"),
        "date",
        &["-d", "2020-07-01 12:00", "+%s %z"],
    );
}

#[test]
fn tree_output() {
    let fx = Fx::new();
    fx.file("a.txt", "")
        .file("b.rs", "")
        .file(".hid", "")
        .file("sub/c.txt", "")
        .file("sub/deep/d.log", "")
        .dir("empty");
    #[cfg(unix)]
    fx.link("a.txt", "lnk");
    let tree = |args: &[&str]| Run::new(&fx.dir).ours("tree", args);
    let t = tree(&[]);
    assert_eq!(t.code, 0);
    assert_eq!(
        t.text(),
        ".\n\u{251c}\u{2500}\u{2500} a.txt\n\u{251c}\u{2500}\u{2500} b.rs\n\u{251c}\u{2500}\u{2500} empty\n\u{251c}\u{2500}\u{2500} lnk -> a.txt\n\u{2514}\u{2500}\u{2500} sub\n    \u{251c}\u{2500}\u{2500} c.txt\n    \u{2514}\u{2500}\u{2500} deep\n        \u{2514}\u{2500}\u{2500} d.log\n\n3 directories, 5 files\n"
    );
    assert_eq!(
        tree(&["--charset=ascii", "sub"]).text(),
        "sub\n|-- c.txt\n`-- deep\n    `-- d.log\n\n1 directory, 2 files\n"
    );
    assert_eq!(
        tree(&["-A", "--noreport", "-L", "1"]).text(),
        ".\n|-- a.txt\n|-- b.rs\n|-- empty\n|-- lnk -> a.txt\n`-- sub\n"
    );
    assert!(tree(&["-a", "--noreport"]).text().contains(".hid\n"));
    assert!(!tree(&[]).text().contains(".hid"));
    let d = tree(&["-d", "--charset=ascii"]).text();
    assert_eq!(d, ".\n|-- empty\n`-- sub\n    `-- deep\n\n3 directories\n");
    assert_eq!(
        tree(&["-P", "*.txt", "--charset=ascii", "--noreport"]).text(),
        ".\n|-- a.txt\n|-- empty\n`-- sub\n    |-- c.txt\n    `-- deep\n"
    );
    assert_eq!(
        tree(&["-I", "sub|empty", "--charset=ascii", "--noreport"]).text(),
        ".\n|-- a.txt\n|-- b.rs\n`-- lnk -> a.txt\n"
    );
    assert_eq!(
        tree(&["-f", "--charset=ascii", "--noreport", "sub"]).text(),
        "sub\n|-- sub/c.txt\n`-- sub/deep\n    `-- sub/deep/d.log\n"
    );
    assert_eq!(
        tree(&["-F", "--charset=ascii", "--noreport", "-L", "1"]).text(),
        ".\n|-- a.txt\n|-- b.rs\n|-- empty/\n|-- lnk -> a.txt\n`-- sub/\n"
    );
    assert_eq!(
        tree(&["--dirsfirst", "--charset=ascii", "--noreport", "-L", "1"]).text(),
        ".\n|-- empty\n|-- sub\n|-- a.txt\n|-- b.rs\n`-- lnk -> a.txt\n"
    );
    assert_eq!(tree(&["empty"]).text(), "empty\n\n0 directories, 0 files\n");
    let missing = tree(&["nonexistent"]);
    assert_eq!(missing.code, 2);
    assert!(missing
        .text()
        .starts_with("nonexistent [error opening dir]"));
    let c = Run::new(&fx.dir)
        .env("TERM", "xterm")
        .ours("tree", &["-C", "--charset=ascii", "--noreport", "-L", "1"])
        .text();
    assert!(c.contains("\u{1b}[01;34msub\u{1b}[0m"), "{c:?}");
}
