//! Differential tests of diff, sed and less (as a plain pass-through) against GNU.
#![cfg(unix)]

mod common;
use common::*;

fn numbered(n: usize, f: impl Fn(usize) -> String) -> String {
    (1..=n).map(|i| format!("{}\n", f(i))).collect()
}

fn diff_fixture() -> Fx {
    let fx = Fx::new();
    let base = numbered(30, |i| format!("line {i}"));
    fx.file("same1", &base).file("same2", &base);
    fx.file("one_change", &base.replace("line 15\n", "line fifteen\n"));
    fx.file(
        "added",
        &base.replace("line 10\n", "line 10\nnew a\nnew b\n"),
    );
    fx.file("deleted", &base.replace("line 20\nline 21\n", ""));
    fx.file(
        "two_hunks",
        &base
            .replace("line 3\n", "three\n")
            .replace("line 28\n", "twenty-eight\n"),
    );
    fx.file(
        "close_hunks",
        &base
            .replace("line 10\n", "ten\n")
            .replace("line 14\n", "fourteen\n"),
    );
    fx.file(
        "start_end",
        &base
            .replace("line 1\n", "first\n")
            .replace("line 30\n", "last\n"),
    );
    fx.file("empty", "");
    fx.file("short_a", "a\nb\nc\n").file("short_b", "a\nx\nc\n");
    fx.file("nonl_a", "a\nb").file("nonl_b", "a\nb\n");
    fx.file("nonl_c", "a\nc");
    fx.file("space_a", "hello   world\nkeep\n  indent\n")
        .file("space_b", "hello world\nkeep\nindent\n");
    fx.file("case_a", "Hello\nWORLD\n")
        .file("case_b", "hello\nworld\n");
    fx.file("blank_a", "a\n\nb\n").file("blank_b", "a\nb\n");
    fx.file("dup_a", "x\nx\nx\ny\n")
        .file("dup_b", "x\ny\nx\nx\n");
    fx.file("abcabba", "a\nb\nc\na\nb\nb\na\n")
        .file("cbabac", "c\nb\na\nb\na\nc\n");
    fx.bytes("bin_a", b"abc\0def\n")
        .bytes("bin_b", b"abc\0xyz\n");
    fx.file("d1/only_a", "x\n")
        .file("d1/common", "1\n2\n3\n")
        .file("d1/sub/deep", "same\n")
        .file("d1/sub/diffs", "a\n");
    fx.file("d2/only_b", "y\n")
        .file("d2/common", "1\ntwo\n3\n")
        .file("d2/sub/deep", "same\n")
        .file("d2/sub/diffs", "b\n");
    let names = [
        "same1",
        "same2",
        "one_change",
        "added",
        "deleted",
        "two_hunks",
        "close_hunks",
        "start_end",
        "empty",
        "short_a",
        "short_b",
        "nonl_a",
        "nonl_b",
        "nonl_c",
        "space_a",
        "space_b",
        "case_a",
        "case_b",
        "blank_a",
        "blank_b",
        "dup_a",
        "dup_b",
        "abcabba",
        "cbabac",
        "bin_a",
        "bin_b",
        "d1/only_a",
        "d1/common",
        "d1/sub/deep",
        "d1/sub/diffs",
        "d2/only_b",
        "d2/common",
        "d2/sub/deep",
        "d2/sub/diffs",
    ];
    for (i, n) in names.iter().enumerate() {
        fx.mtime(n, 1_600_000_000 + i as u64 * 100);
    }
    fx
}

#[test]
fn diff_normal_and_unified() {
    let fx = diff_fixture();
    let pairs = [
        ("same1", "same2"),
        ("same1", "one_change"),
        ("same1", "added"),
        ("same1", "deleted"),
        ("same1", "two_hunks"),
        ("same1", "close_hunks"),
        ("same1", "start_end"),
        ("same1", "empty"),
        ("empty", "same1"),
        ("empty", "empty"),
        ("short_a", "short_b"),
        ("nonl_a", "nonl_b"),
        ("nonl_b", "nonl_a"),
        ("nonl_a", "nonl_c"),
        ("space_a", "space_b"),
        ("case_a", "case_b"),
        ("blank_a", "blank_b"),
        ("bin_a", "bin_b"),
        ("one_change", "same1"),
    ];
    for (a, b) in pairs {
        for flags in [
            &[][..],
            &["-u"],
            &["-U1"],
            &["-U0"],
            &["-U5"],
            &["--unified=2"],
            &["-q"],
            &["-s"],
            &["-i"],
            &["-w"],
            &["-b"],
            &["-B"],
            &["-uw"],
            &["-ui"],
            &["-a"],
            &["--brief"],
        ] {
            let mut args: Vec<&str> = flags.to_vec();
            args.extend([a, b]);
            same_err(&fx, "diff", &args);
        }
    }
    same_err(&fx, "diff", &["-u", "dup_a", "dup_b"]);
    same_err(&fx, "diff", &["dup_a", "dup_b"]);
    same_err(
        &fx,
        "diff",
        &["--label", "A", "--label", "B", "-u", "same1", "one_change"],
    );
    same_err(&fx, "diff", &["-u", "same1", "nonexistent"]);
    same_err(&fx, "diff", &["same1"]);
    same_err(&fx, "diff", &[]);
    same_stdin(&fx, "diff", &["-", "short_a"], "a\nb\nc\n");
}

#[test]
fn diff_directories() {
    let fx = diff_fixture();
    for args in [
        &["d1", "d2"][..],
        &["-r", "d1", "d2"],
        &["-ru", "d1", "d2"],
        &["-rq", "d1", "d2"],
        &["-rN", "d1", "d2"],
        &["-rs", "d1", "d2"],
        &["-r", "-x", "common", "d1", "d2"],
        &["d1", "same1"],
        &["same1", "d1"],
        &["d1/common", "d2"],
        &["d1/sub", "d2/sub"],
    ] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("diff", args),
            Run::new(&fx.dir).ours("diff", args),
        );
        // Headers carry the modification times; files were set to distinct values so they match.
        assert_eq!(o.text(), g.text(), "diff {args:?}");
        assert_eq!(o.err, g.err, "stderr of diff {args:?}");
        assert_eq!(o.code, g.code, "status of diff {args:?}");
    }
}

fn sed_cases() -> Vec<(&'static str, &'static str)> {
    let text = "alpha\nbeta gamma\n\ndelta delta\nEpsilon 42 zeta\n  indented line\nlast line without\nthe end\n";
    let _ = text;
    vec![
        ("s/a/X/", "alpha\nbeta gamma\n"),
        ("s/a/X/g", "alpha\nbeta gamma\n"),
        ("s/a/X/2", "banana\n"),
        ("s/a/X/2g", "banana\n"),
        ("s/[aeiou]/<&>/g", "education\n"),
        ("s/\\(.\\)\\(.\\)/\\2\\1/g", "abcdef\n"),
        ("s/\\(b\\)\\(a\\)\\(n\\)/\\3\\2\\1/", "banana\n"),
        ("s/b*/-/g", "abc\n"),
        ("s/x*/-/g", "abc\n"),
        ("s/^/> /", "a\nb\n"),
        ("s/$/ </", "a\nb\n"),
        ("s/ *$//", "trail   \nnone\n"),
        ("s/^[ \\t]*//", "  lead\n\tx\n"),
        ("s/a/&&/g", "banana\n"),
        ("s/a/\\&/", "banana\n"),
        ("s|/usr/bin|/bin|g", "/usr/bin/x:/usr/bin/y\n"),
        ("s,a,b,", "aaa\n"),
        ("s/A/x/I", "banana\n"),
        ("s/a/\\n/", "banana\n"),
        ("s/\\n//", "abc\n"),
        ("s/\\t/ /", "a\tb\n"),
        ("s/.*/\\U&/", "shout\n"),
        ("s/.*/\\L&/", "QUIET\n"),
        ("s/\\w\\+/\\u&/g", "hello big world\n"),
        ("s/\\(.*\\)@\\(.*\\)/\\2 at \\1/", "user@host\n"),
        ("s/[0-9]\\+/(&)/g", "a1b22c333\n"),
        ("s/a\\|b/X/g", "abcab\n"),
        ("s/a\\{2\\}/X/", "caab\n"),
        ("s/\\bfoo\\b/X/g", "foo foobar foo\n"),
        ("s/a/b/;s/b/c/", "a\n"),
        ("s/x/y/p", "x\nz\n"),
        ("s/\\//|/g", "a/b/c\n"),
        ("s/\\./,/g", "1.5.6\n"),
        ("2d", "a\nb\nc\n"),
        ("$d", "a\nb\nc\n"),
        ("1d", "a\nb\nc\n"),
        ("/b/d", "a\nb\nc\n"),
        ("/b/!d", "a\nb\nc\n"),
        ("2,3d", "a\nb\nc\nd\n"),
        ("2,$d", "a\nb\nc\nd\n"),
        ("2,+1d", "a\nb\nc\nd\ne\n"),
        ("2,~2d", "a\nb\nc\nd\ne\n"),
        ("1~2d", "a\nb\nc\nd\ne\n"),
        ("0~2d", "a\nb\nc\nd\ne\n"),
        ("/b/,/d/d", "a\nb\nc\nd\ne\n"),
        ("/b/,/b/d", "a\nb\nc\nb\ne\n"),
        ("/x/,/y/d", "a\nx\nb\n"),
        ("0,/a/d", "a\na\nb\n"),
        ("1,/a/d", "a\na\nb\n"),
        ("2,1d", "a\nb\nc\n"),
        ("3,5d", "a\nb\nc\nd\ne\nf\n"),
        ("/a/I d", "A\nb\n"),
        ("\\,b,d", "a\nb\nc\n"),
        ("2!d", "a\nb\nc\n"),
        ("1!G;h;$!d", "1\n2\n3\n"),
        ("$!N;P;D", "a\nb\nc\n"),
        ("N;s/\\n/+/", "a\nb\nc\nd\n"),
        ("N;N;s/\\n/,/g", "a\nb\nc\nd\ne\n"),
        (":a;N;$!ba;s/\\n/ /g", "a\nb\nc\n"),
        ("n;d", "1\n2\n3\n4\n5\n"),
        ("$!N;$!D", "1\n2\n3\n4\n"),
        ("G", "a\nb\n"),
        ("g", "a\nb\n"),
        ("h;G", "a\nb\n"),
        ("x;G", "a\nb\n"),
        ("H;$!d;x;s/\\n/,/g", "a\nb\nc\n"),
        ("p", "a\nb\n"),
        ("P", "a\nb\n"),
        ("=", "a\nb\n"),
        ("1q", "a\nb\nc\n"),
        ("2q", "a\nb\nc\n"),
        ("1Q", "a\nb\nc\n"),
        ("/b/q", "a\nb\nc\n"),
        ("y/abc/xyz/", "aabbcc\n"),
        ("y/ab/\\n\\t/", "abab\n"),
        ("y,a,b,", "aaa\n"),
        ("1i\\\nhead", "a\nb\n"),
        ("1i head", "a\nb\n"),
        ("$a tail", "a\nb\n"),
        ("2a\\\nafter\\\nmore", "a\nb\nc\n"),
        ("2c changed", "a\nb\nc\n"),
        ("2,3c once", "a\nb\nc\nd\n"),
        ("/b/c\\\nreplaced", "a\nb\nc\n"),
        ("s/a/b/;t;s/$/!/", "a\nc\n"),
        ("s/a/b/;T;s/$/!/", "a\nc\n"),
        (":x;s/aa/a/;tx", "aaaaa\n"),
        ("/a/b end;s/$/!/;:end", "a\nc\n"),
        ("/a/{s/a/b/;p}", "a\nc\n"),
        ("/a/{/b/d}", "a\nb\nab\n"),
        ("2{s/b/B/;s/$/!/}", "a\nb\nc\n"),
        ("1{N;N;d}", "a\nb\nc\nd\n"),
        ("s/a/b/ ; s/c/d/", "ac\n"),
        ("# comment\ns/a/b/", "a\n"),
        ("s/a/b/ # trailing", "a\n"),
        ("s/\\(a\\)\\|b/[\\1]/g", "ab\n"),
        ("s/\\(.\\)\\1/<\\1\\1>/g", "aabbcd\n"),
        ("s//X/", "abc\n"),
        ("/b/s//X/", "abc\n"),
        ("s/é/e/g", "café\n"),
        ("s/.$//", "abc\n"),
        ("s/^.//", "abc\n"),
        ("s/[^,]*,//2", "a,b,c,d\n"),
        ("s/\\s\\+/_/g", "a  b \t c\n"),
        ("$!d", "a\nb"),
        ("s/b/X/", "a\nb"),
        ("p", "a"),
        ("$a end", "a"),
        ("a x", "a"),
        ("1~3d", "1\n2\n3\n4\n5\n6\n7\n"),
        ("2~3p", "1\n2\n3\n4\n5\n6\n7\n"),
    ]
}

#[test]
fn sed_scripts() {
    let fx = Fx::new();
    for (script, input) in sed_cases() {
        for flags in [&[][..], &["-n"]] {
            let mut args: Vec<&str> = flags.to_vec();
            args.push(script);
            let r = Run::new(&fx.dir).stdin(input.as_bytes());
            let (g, o) = (r.gnu("sed", &args), r.ours("sed", &args));
            assert_eq!(o.text(), g.text(), "sed {args:?} on {input:?}");
            assert_eq!(
                o.code, g.code,
                "status of sed {args:?} on {input:?}\nours: {}\nGNU: {}",
                o.err, g.err
            );
        }
    }
}

#[test]
fn sed_extended_and_options() {
    let fx = Fx::new();
    fx.file("f1", "one\ntwo\nthree\n")
        .file("f2", "four\nfive\n");
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["-E", "s/(a+)(b+)/\\2\\1/"], "aabbb\n"),
        (vec!["-E", "s/a|b/X/g"], "abc\n"),
        (vec!["-E", "s/(.)\\1/<&>/g"], "aabbc\n"),
        (vec!["-r", "s/[0-9]+/N/g"], "a12b3\n"),
        (vec!["-E", "s/^(.*) (.*)$/\\2 \\1/"], "hello world\n"),
        (vec!["-E", "/^(a|b)+$/d"], "abab\nabc\n"),
        (vec!["-e", "s/a/b/", "-e", "s/b/c/"], "a\n"),
        (vec!["-n", "-e", "2p", "-e", "3p"], "1\n2\n3\n4\n"),
        (vec!["--expression=s/a/b/"], "a\n"),
        (vec!["-s", "-n", "$p", "f1", "f2"], ""),
        (vec!["-n", "$p", "f1", "f2"], ""),
        (vec!["1d", "f1", "f2"], ""),
        (vec!["-s", "1d", "f1", "f2"], ""),
        (vec!["-n", "/e/p", "f1", "-"], "from stdin e\n"),
        (vec!["-z", "s/\\n/,/g"], "a\nb\nc\n"),
        (vec!["--posix", "s/a/b/"], "a\n"),
        (vec!["-n", "$="], "a\nb\nc\n"),
        (vec!["-n", "/a/{=;p}"], "xa\nb\na\n"),
    ];
    for (args, input) in cases {
        let r = Run::new(&fx.dir).stdin(input.as_bytes());
        let (g, o) = (r.gnu("sed", &args), r.ours("sed", &args));
        assert_eq!(o.text(), g.text(), "sed {args:?}");
        assert_eq!(o.code, g.code, "status of sed {args:?}");
    }
    // Script files, errors and exit statuses.
    fx.file("script.sed", "s/a/b/\n2d\n");
    for args in [
        &["-f", "script.sed", "f1"][..],
        &["-n", "-f", "script.sed", "f1"],
    ] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("sed", args),
            Run::new(&fx.dir).ours("sed", args),
        );
        assert_eq!(o.text(), g.text(), "sed {args:?}");
    }
    for args in [
        &["s/a/b"][..],
        &["k"],
        &["{p"],
        &["}"],
        &["y/ab/c/"],
        &["b nolabel"],
        &["s/a/b/0"],
        &[],
        &["-f", "nonexistent"],
        &["p", "nonexistent"],
        &["--bogus", "p"],
    ] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("sed", args),
            Run::new(&fx.dir).ours("sed", args),
        );
        assert_eq!(
            o.code, g.code,
            "status of sed {args:?}\nours: {}\nGNU: {}",
            o.err, g.err
        );
        assert_eq!(o.text(), g.text());
    }
    let r = |args: &[&str]| {
        (
            Run::new(&fx.dir).gnu("sed", args),
            Run::new(&fx.dir).ours("sed", args),
        )
    };
    let (g, o) = r(&["p", "f1", "nonexistent", "f2"]);
    assert_eq!((o.text(), o.code), (g.text(), g.code));
    let (g, o) = r(&["2q5", "f1"]);
    assert_eq!(o.code, g.code);
    assert_eq!(o.text(), g.text());
}

#[test]
fn sed_in_place() {
    scenario(
        || {
            let fx = Fx::new();
            fx.file("a.txt", "one\ntwo\nthree\n")
                .file("b.txt", "four\nfive")
                .file("keep", "unchanged\n");
            fx
        },
        &[
            &["sed", "-i", "s/o/0/g", "a.txt", "b.txt"],
            &["cat", "a.txt", "b.txt"],
            &["sed", "-i.bak", "1d", "a.txt"],
            &["cat", "a.txt", "a.txt.bak"],
            &["sed", "-i", "-n", "2p", "a.txt"],
            &["cat", "a.txt"],
            &["sed", "-i", "$a end", "b.txt"],
            &["cat", "b.txt"],
            &["sed", "-i", "s/x/y/", "nonexistent"],
            &["sed", "--in-place=.orig", "s/unchanged/changed/", "keep"],
            &["cat", "keep", "keep.orig"],
        ],
    );
}

#[test]
fn less_passes_text_through_when_not_a_terminal() {
    let fx = Fx::standard();
    same(&fx, "less", &["a.txt"]);
    same(&fx, "less", &["a.txt", "B.txt"]);
    same_stdin(&fx, "less", &[], "piped\ntext\n");
    same(&fx, "less", &["-N", "a.txt"]);
    same(&fx, "less", &["-F", "a.txt"]);
    same(&fx, "less", &["nonexistent"]);
}
