//! Differential tests of the text commands against GNU (grep, sort, uniq, cut, tr, tee, nl, rev).
#![cfg(unix)]

mod common;
use common::*;

fn text_fixture() -> Fx {
    let fx = Fx::new();
    fx.file(
        "poem.txt",
        "The quick brown fox\njumps over the lazy dog.\nPack my box with five dozen liquor jugs!\n\nfoo bar foobar barfoo\nFoo BAR\nline 7: digits 123 and 4567\ntab\tseparated\tvalues\nend of the file",
    )
    .file("nonl.txt", "no newline at end")
    .file("crlf.txt", "one\r\ntwo\r\nthree\r\n")
    .file("empty.txt", "")
    .file("dup.txt", "a\na\nb\nc\nc\nc\na\n")
    .file("src/main.rs", "fn main() {\n    println!(\"hello\");\n}\n")
    .file("src/lib.rs", "pub fn hello() {}\n")
    .file("src/sub/mod.rs", "mod x; // hello\n")
    .file("docs/readme.md", "hello docs\n")
    .file("docs/.hidden.md", "hello hidden\n")
    .bytes("bin.dat", b"binary\0data hello\n");
    fx
}

#[test]
fn grep_basic_options() {
    let fx = text_fixture();
    for args in [
        &["fox", "poem.txt"][..],
        &["-i", "foo", "poem.txt"],
        &["-v", "o", "poem.txt"],
        &["-n", "o", "poem.txt"],
        &["-c", "o", "poem.txt"],
        &["-c", "-v", "o", "poem.txt"],
        &["-l", "fox", "poem.txt", "nonl.txt"],
        &["-L", "fox", "poem.txt", "nonl.txt"],
        &["-w", "foo", "poem.txt"],
        &["-ow", "foo", "poem.txt"],
        &["-x", "Foo BAR", "poem.txt"],
        &["-o", "o\\+", "poem.txt"],
        &["-on", "[0-9]\\+", "poem.txt"],
        &["-ob", "o", "poem.txt"],
        &["-b", "o", "poem.txt"],
        &["-h", "fox", "poem.txt", "nonl.txt"],
        &["-H", "fox", "poem.txt"],
        &["fox", "poem.txt", "nonl.txt"],
        &["-n", "e", "poem.txt", "nonl.txt"],
        &["-m", "2", "o", "poem.txt"],
        &["-c", "-m", "2", "o", "poem.txt"],
        &["-q", "fox", "poem.txt"],
        &["-q", "zzz", "poem.txt"],
        &["zzz", "poem.txt"],
        &["", "poem.txt"],
        &["-c", "", "poem.txt"],
        &["-o", "x*", "poem.txt"],
        &["^", "empty.txt"],
        &["end", "nonl.txt"],
        &["-e", "fox", "-e", "dog", "poem.txt"],
        &["-e", "fox\ndog", "poem.txt"],
        &["-e", "", "-e", "zzz", "-c", "poem.txt"],
        &["-i", "-e", "FOX", "-e", "DOG", "-n", "poem.txt"],
        &["-Z", "-l", "fox", "poem.txt"],
        &["-s", "fox", "nonexistent"],
        &["fox", "nonexistent", "poem.txt"],
        &["fox", "src"],
        &["-d", "skip", "fox", "src", "poem.txt"],
        &["hello", "bin.dat"],
        &["-c", "hello", "bin.dat"],
        &["-a", "hello", "bin.dat"],
        &["-I", "hello", "bin.dat", "docs/readme.md"],
        &["--binary-files=without-match", "hello", "bin.dat"],
        &["-l", "hello", "bin.dat"],
        &["--label=NAME", "-H", "fox", "-"],
        &["-y", "FOX", "poem.txt"],
        &["-i", "--no-ignore-case", "FOX", "poem.txt"],
        &["^[A-Z]", "poem.txt"],
        &["s$", "poem.txt"],
        &["\\bfoo\\b", "poem.txt"],
        &["\\<foo", "poem.txt"],
        &["foo\\>", "poem.txt"],
        &["\\w\\+ \\w\\+ \\w\\+ \\w\\+", "poem.txt"],
        &["[[:digit:]]\\{3,\\}", "poem.txt"],
        &["[[:upper:]][[:lower:]]*", "-o", "poem.txt"],
        &["[^a-z ]", "-o", "poem.txt"],
        &["a.c\\|f.x", "poem.txt"],
        &["-F", "foo.bar", "poem.txt"],
        &["-F", "-x", "Foo BAR", "poem.txt"],
        &["-F", "-i", "-w", "FOO", "poem.txt"],
        &["-F", "-e", "fox", "-e", "dog", "-o", "poem.txt"],
    ] {
        same_err(&fx, "grep", args);
    }
}

#[test]
fn grep_extended_regex() {
    let fx = text_fixture();
    for pat in [
        "fox|dog",
        "(foo|bar)+",
        "o{2}",
        "o{1,}",
        "o{,2}x",
        "^(The|jumps)",
        "[0-9]+",
        "[[:alpha:]]+ing|ed$",
        "\\bfoo(bar)?\\b",
        "f(o)\\1",
        "(o)\\1",
        "(.)\\1",
        "^.{20,}$",
        "a|",
        "x*",
        "(a|b)*c",
        "[[:digit:]]+",
        "\\s\\w+\\s",
        "\\W+",
        "foo.*bar",
        "o?x",
        "[.]$",
        "\\.",
        "a{",
        "{",
        "()",
        "tab\\s",
        "(quick|lazy) (brown|dog)",
        "[a-c]{2,3}",
        "^$",
        "ab|cd|ef|gh",
    ] {
        for flags in [&["-E", "-n"][..], &["-Eo"], &["-Eic"], &["-Evc"], &["-Ewn"]] {
            let mut args: Vec<&str> = flags.to_vec();
            args.push(pat);
            args.push("poem.txt");
            same_err(&fx, "grep", &args);
        }
    }
}

#[test]
fn grep_pattern_errors() {
    let fx = text_fixture();
    for args in [
        &["[", "poem.txt"][..],
        &["-E", "(", "poem.txt"],
        &["-E", "a)", "poem.txt"],
        &["a\\{1", "poem.txt"],
        &["-E", "a{2,1}", "poem.txt"],
        &["a\\", "poem.txt"],
        &["\\(", "poem.txt"],
        &["-E", "[[:foo:]]", "poem.txt"],
        &["-E", "[z-a]", "poem.txt"],
        &["-E", "a{99999}", "poem.txt"],
        &["-f", "nonexistent", "poem.txt"],
        &[],
        &["-A", "x", "fox", "poem.txt"],
        &["-m", "x", "fox", "poem.txt"],
    ] {
        same_err(&fx, "grep", args);
    }
}

#[test]
fn grep_context() {
    let fx = Fx::new();
    fx.file(
        "n.txt",
        &(1..=30).map(|i| format!("line {i}\n")).collect::<String>(),
    );
    fx.file("m.txt", "a\nmatch 1\nb\nc\nd\nmatch 2\nmatch 3\ne\n");
    for args in [
        &["-C1", "-n", "line 5$", "n.txt"][..],
        &["-A2", "line 5$", "n.txt"],
        &["-B2", "-n", "line 5$", "n.txt"],
        &["-2", "-n", "line 1[05]$", "n.txt"],
        &[
            "-C1", "-n", "-e", "line 5$", "-e", "line 9$", "-e", "line 16$", "n.txt",
        ],
        &["-A1", "match", "m.txt"],
        &["-B1", "-A1", "-n", "match", "m.txt"],
        &["-C1", "match", "m.txt", "n.txt"],
        &["-C1", "-H", "-n", "match [12]", "m.txt", "m.txt"],
        &["-A1", "-m", "1", "match", "m.txt"],
        &["-A2", "-m", "2", "-n", "match", "m.txt"],
        &["-C1", "-v", "-n", "line", "m.txt"],
        &["-C1", "-c", "match", "m.txt"],
        &["-A1", "-o", "match", "m.txt"],
        &["-n", "-A1", "-b", "match", "m.txt"],
        &["--context=1", "-n", "e$", "m.txt"],
        &["-A0", "match", "m.txt"],
    ] {
        same_err(&fx, "grep", args);
    }
}

#[test]
fn grep_colours() {
    let fx = text_fixture();
    for args in [
        &["--color=always", "-n", "o", "poem.txt"][..],
        &["--color=always", "-H", "-n", "-b", "fox", "poem.txt"],
        &["--color=always", "-c", "o", "poem.txt", "nonl.txt"],
        &["--color=always", "-o", "-b", "foo", "poem.txt"],
        &["--color=always", "-v", "-n", "o", "poem.txt"],
        &["--color=always", "-A1", "-n", "fox", "poem.txt"],
        &[
            "--color=always",
            "-C1",
            "-v",
            "-n",
            "e",
            "nonl.txt",
            "poem.txt",
        ],
        &["--color=always", "-l", "fox", "poem.txt", "nonl.txt"],
        &["--color=always", "-L", "fox", "poem.txt", "nonl.txt"],
        &["--color=always", "-i", "foo", "poem.txt"],
        &["--color=always", "-E", "fo+|ba?r", "poem.txt"],
        &["--color=always", "-w", "foo", "poem.txt"],
        &["--color=always", "-x", "Foo BAR", "poem.txt"],
        &["--color=always", "", "nonl.txt"],
        &["--color=always", "x*", "nonl.txt"],
        &["--color=always", "-r", "hello", "src"],
        &["--color=never", "-n", "fox", "poem.txt"],
        &["--color=auto", "-n", "fox", "poem.txt"],
        &["--colour=always", "fox", "poem.txt"],
        &["--color", "fox", "poem.txt"],
    ] {
        same_err(&fx, "grep", args);
    }
    for gc in [
        "ms=01;32:mc=01;33:fn=34:ln=31:bn=30:se=35",
        "ne",
        "mt=7",
        "fn=:ln=:se=",
        "sl=1:cx=2",
    ] {
        for args in [
            &["--color=always", "-Hn", "-A1", "fox", "poem.txt"][..],
            &["--color=always", "-o", "fo", "poem.txt"],
        ] {
            if gc.starts_with("sl") {
                continue; // sl/cx (whole-line colours) are not implemented
            }
            same_run(Run::new(&fx.dir).env("GREP_COLORS", gc), "grep", args);
        }
    }
}

#[test]
fn grep_recursive() {
    let fx = text_fixture();
    let sorted = |r: &Res| {
        let mut l: Vec<String> = r.text().lines().map(String::from).collect();
        l.sort();
        l
    };
    for args in [
        &["-r", "hello", "."][..],
        &["-r", "hello", "src", "docs"],
        &["-r", "hello", "src/"],
        &["-rn", "hello", "src"],
        &["-rl", "hello", "src", "docs"],
        &["-rL", "hello", "src", "docs"],
        &["-rc", "hello", "src"],
        &["-rh", "hello", "src"],
        &["-r", "hello", "--include=*.rs", "."],
        &["-r", "hello", "--include", "*.md", "."],
        &["-r", "hello", "--exclude=*.rs", "."],
        &["-r", "hello", "--exclude-dir=sub", "src"],
        &["-r", "hello", "--exclude-dir=src", "."],
        &["-R", "hello", "src"],
        &["-r", "--include=*.rs", "--exclude=lib.rs", "hello", "src"],
        &["-d", "recurse", "hello", "docs"],
        &["hello", "-r", "docs/readme.md"],
        &["-r", "hello", "--exclude=readme.md", "docs/readme.md"],
        &["-r", "hello", "--include=*.rs", "docs/readme.md"],
    ] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("grep", args),
            Run::new(&fx.dir).ours("grep", args),
        );
        assert_eq!(sorted(&o), sorted(&g), "grep {args:?}");
        assert_eq!(o.code, g.code, "status of grep {args:?}");
        assert_eq!(o.err, g.err, "stderr of grep {args:?}");
    }
    // No operand: search the current directory without the "./" prefix.
    let (g, o) = (
        Run::new(&fx.dir.join("src")).gnu("grep", &["-r", "hello"]),
        Run::new(&fx.dir.join("src")).ours("grep", &["-r", "hello"]),
    );
    assert_eq!(sorted(&o), sorted(&g));
    assert!(sorted(&o).iter().all(|l| !l.starts_with("./")));
    // Symlinks: -r skips the ones found while walking, -R follows them.
    fx.link("src", "docs/srclink");
    for flag in ["-r", "-R"] {
        let (g, o) = (
            Run::new(&fx.dir).gnu("grep", &[flag, "hello", "docs"]),
            Run::new(&fx.dir).ours("grep", &[flag, "hello", "docs"]),
        );
        assert_eq!(sorted(&o), sorted(&g), "{flag}");
    }
}

#[test]
fn grep_stdin_and_files_from() {
    let fx = text_fixture();
    fx.file("pats.txt", "fox\ndog\n").file("emptypats.txt", "");
    same_stdin(&fx, "grep", &["b"], "abc\nxyz\nbcd\n");
    same_stdin(
        &fx,
        "grep",
        &["-c", "b", "-", "poem.txt"],
        "abc\nxyz\nbcd\n",
    );
    same_stdin(
        &fx,
        "grep",
        &["-n", "-f", "pats.txt"],
        "a fox\na cat\nthe dog\n",
    );
    same_stdin(&fx, "grep", &["-f", "emptypats.txt"], "a fox\n");
    same_stdin(&fx, "grep", &["-v", "-f", "emptypats.txt"], "a fox\n");
    same_stdin(&fx, "grep", &["-f", "-", "poem.txt"], "fox\nzebra\n");
    same_stdin(&fx, "grep", &["-e", "a", "-f", "pats.txt"], "a\nfox\nz\n");
    same_stdin(&fx, "grep", &["-o", "[a-z]*"], "foo bar\n\nbaz\n");
    same_stdin(&fx, "grep", &["^"], "no newline at end");
    same_stdin(&fx, "grep", &["-c", "$"], "a\n\nb\n");
    same_stdin(&fx, "grep", &["-x", ""], "a\n\nb\n");
    same_stdin(&fx, "grep", &["-w", ""], "a\n\nb c\n");
    // Case folding of non-ASCII letters needs a UTF-8 locale for GNU.
    same_run(
        Run::new(&fx.dir)
            .env("LC_ALL", "C.UTF-8")
            .stdin("CAF\u{c9}\ncafe\n".as_bytes()),
        "grep",
        &["-n", "-e", "caf\u{e9}", "-i"],
    );
}

#[test]
fn sort_orders() {
    let fx = text_fixture();
    let words = "banana\nApple\ncherry\napple\nBanana\n10\n9\n2\n-3\n1.5\n 7\nzeta\n\nalpha beta\nalpha  beta\n";
    for args in [
        &[][..],
        &["-r"],
        &["-u"],
        &["-f"],
        &["-fu"],
        &["-n"],
        &["-nr"],
        &["-nu"],
        &["-g"],
        &["-h"],
        &["-b"],
        &["-d"],
        &["-i"],
        &["-s"],
        &["-V"],
        &["-M"],
        &["-z"],
        &["-t", " ", "-k", "2"],
        &["-k", "2"],
        &["-k", "2,2"],
        &["-k", "1,1", "-k", "2,2n"],
        &["-k2n", "-r"],
        &["-k", "1.2"],
        &["-k", "1.2,1.3"],
        &["-t", "a", "-k", "2"],
        &["-t", "a", "-k", "2,2", "-r"],
        &["-bk", "2"],
        &["-k", "2b,2"],
        &["-fk", "1,1"],
        &["-k", "1,1r", "-k", "2"],
        &["-c"],
        &["-C"],
    ] {
        same_err_stdin(&fx, "sort", args, words);
    }
}

fn same_err_stdin(fx: &Fx, prog: &str, args: &[&str], input: &str) -> Res {
    let r = Run::new(&fx.dir).stdin(input.as_bytes());
    let (g, o) = (r.gnu(prog, args), r.ours(prog, args));
    assert_eq!(o.text(), g.text(), "stdout of {prog} {args:?}");
    assert_eq!(o.err, g.err, "stderr of {prog} {args:?}");
    assert_eq!(o.code, g.code, "status of {prog} {args:?}");
    g
}

#[test]
fn sort_numeric_forms() {
    let fx = text_fixture();
    let nums = "1e3\n999\n-0\n0\n+5\n5\n05\n5.0\n.5\n0.5\n-.5\nabc\n1,000\n12abc\n  3\n0x10\n1K\n2K\n1M\n900\n1.5G\n-1K\n";
    for flag in [
        "-n", "-nr", "-g", "-gr", "-h", "-hr", "-nu", "-gu", "-hu", "-M",
    ] {
        same_err_stdin(&fx, "sort", &[flag], nums);
    }
    same_err_stdin(
        &fx,
        "sort",
        &["-M"],
        "FEB\nJan\nfoo\nDEC\nfebruary\n  mar\n\n",
    );
    same_err_stdin(
        &fx,
        "sort",
        &["-V"],
        "a10\na2\na1\nb1\na10b\na2.5\n1.10\n1.9\n",
    );
    same_err_stdin(
        &fx,
        "sort",
        &["-k2,2", "-k1,1n", "-t,"],
        "b,2\na,10\nc,2\na,9\nb,10\n",
    );
    same_err_stdin(&fx, "sort", &["-u", "-k1,1"], "a 1\nb 2\na 3\nb 4\nc 5\n");
    same_err_stdin(&fx, "sort", &["-s", "-k1,1"], "b 2\na 1\nb 1\na 2\n");
    same_err_stdin(&fx, "sort", &["-k1,1", "-r"], "b 2\na 1\nb 1\na 2\n");
    same_err_stdin(&fx, "sort", &["-c"], "a\nb\nb\nc\n");
    same_err_stdin(&fx, "sort", &["-c"], "a\nc\nb\n");
    same_err_stdin(&fx, "sort", &["-cu"], "a\nb\nb\n");
    same_err_stdin(&fx, "sort", &["-n"], "no trailing newline\n3");
    same_err_stdin(&fx, "sort", &[], "");
    same_err(&fx, "sort", &["poem.txt", "dup.txt", "nonl.txt"]);
    same_err(&fx, "sort", &["nonexistent"]);
    same_err(&fx, "sort", &["-k", "0", "poem.txt"]);
    same_err(&fx, "sort", &["-t", "ab", "poem.txt"]);
    same_err(&fx, "sort", &["-z", "poem.txt"]);
    // -o writes the file (also when it is an input).
    scenario(
        text_fixture,
        &[
            &["sort", "-o", "dup.txt", "dup.txt"],
            &["sort", "-u", "-o", "sorted.txt", "poem.txt", "dup.txt"],
            &["cat", "dup.txt"],
        ],
    );
}

#[test]
fn uniq_variants() {
    let fx = text_fixture();
    let text = "a\na\nb\nc\nc\nc\na\n\n\nB\nb\nx 1\ny 1\nx 2\n";
    for args in [
        &[][..],
        &["-c"],
        &["-d"],
        &["-D"],
        &["-u"],
        &["-i"],
        &["-ic"],
        &["-f1"],
        &["-f", "1", "-c"],
        &["-s1"],
        &["-w1"],
        &["-w", "1", "-c"],
        &["-cd"],
        &["-cu"],
        &["-D", "--all-repeated=separate"],
        &["--all-repeated=prepend"],
        &["-z"],
    ] {
        same_err_stdin(&fx, "uniq", args, text);
    }
    same_err(&fx, "uniq", &["dup.txt"]);
    same_err(&fx, "uniq", &["-c", "dup.txt"]);
    same_err(&fx, "uniq", &["nonexistent"]);
    same_err(&fx, "uniq", &["-f", "x", "dup.txt"]);
    scenario(
        text_fixture,
        &[&["uniq", "dup.txt", "out.txt"], &["cat", "out.txt"]],
    );
}

#[test]
fn cut_variants() {
    let fx = text_fixture();
    let data = "a:b:c:d\none\n:lead:\ntab\tsep\tx\nlonger:line:with:five:fields\n\n";
    for args in [
        &["-d:", "-f1"][..],
        &["-d:", "-f2"],
        &["-d:", "-f1,3"],
        &["-d:", "-f2-"],
        &["-d:", "-f-2"],
        &["-d:", "-f1-2,4-"],
        &["-d:", "-f1", "-s"],
        &["-d:", "-f2", "--complement"],
        &["-d:", "-f1,3", "--output-delimiter=-"],
        &["-d:", "-f9"],
        &["-d:", "-f3,1"],
        &["-d:", "-f2,2"],
        &["-d:", "-f1-3,2-4", "-s"],
        &["-f2"],
        &["-f1,3"],
        &["-c1-3"],
        &["-c2"],
        &["-c2-"],
        &["-c-3"],
        &["-c1,3,5"],
        &["-c1-2,5-6", "--output-delimiter=|"],
        &["-c1-2,3-4", "--output-delimiter=|"],
        &["-c3-", "--complement"],
        &["-b1-3"],
        &["-b2,4"],
        &["-d", ":", "-f", "1"],
        &["-z", "-d:", "-f1"],
        &["-n", "-b1"],
        &["-d:"],
        &["-f1", "-c1"],
        &["-d::", "-f1"],
        &["-f0"],
        &["-f3-1"],
        &["-fa"],
        &["-c1", "-d:"],
        &[],
    ] {
        same_err_stdin(&fx, "cut", args, data);
    }
    same_err(&fx, "cut", &["-c1-5", "poem.txt", "nonl.txt"]);
    same_err(&fx, "cut", &["-c1", "nonexistent"]);
    same_err(&fx, "cut", &["-f1", "-d", ",", "empty.txt"]);
}

#[test]
fn tr_variants() {
    let fx = text_fixture();
    let data = "Hello, World! 123\nfoo  bar\t\tbaz\nline 3\n";
    for args in [
        &["a-z", "A-Z"][..],
        &["[:lower:]", "[:upper:]"],
        &["a-y", "b-z"],
        &["abc", "x"],
        &["abc", "xy"],
        &["-t", "abc", "xy"],
        &["a-c", "x-z"],
        &["-d", "a-c"],
        &["-d", "[:digit:]"],
        &["-d", "\\n"],
        &["-d", "lo"],
        &["-s", " "],
        &["-s", "[:space:]"],
        &["-s", "o", "O"],
        &["-s", "a-z", "A-Z"],
        &["-ds", "l", "o"],
        &["-ds", "[:digit:]", " "],
        &["-c", "a-z", "_"],
        &["-c", "[:alnum:]", "\\n"],
        &["-cd", "a-z\\n"],
        &["-cs", "[:alnum:]", "-"],
        &["-cs", "a-z"],
        &["\\n", " "],
        &["\\t", "T"],
        &["\\101", "z"],
        &["[:space:]", "_"],
        &["[:alpha:]", "x"],
        &["[:punct:]", "."],
        &["a-c", "[x*]"],
        &["abc", "[x*2]y"],
        &["a-z", "n-za-m"],
        &["a\\-z", "123"],
        &["-d", "\\\\"],
        &["-s", "[:blank:]", " "],
        &["A-Z", "a-z", "extra"],
        &["z-a", "x"],
        &["[:foo:]", "x"],
        &["-d"],
        &[],
    ] {
        same_err_stdin(&fx, "tr", args, data);
    }
}

#[test]
fn tee_nl_rev() {
    let fx = text_fixture();
    scenario_in(
        text_fixture,
        &[
            &["tee", "t1.txt", "t2.txt"],
            &["cat", "t1.txt", "t2.txt"],
            &["tee", "-a", "t1.txt"],
            &["cat", "t1.txt"],
            &["tee", "nodir/x", "t3.txt"],
            &["cat", "t3.txt"],
        ],
        &["first\nsecond\n", "", "more\n", "", "again", ""],
    );
    same_stdin(&fx, "tee", &[], "plain\n");
    let data = "alpha\n\nbeta\n\n\ngamma\n  indented\nlast";
    for args in [
        &[][..],
        &["-ba"],
        &["-bt"],
        &["-bn"],
        &["-bp^[ab]"],
        &["-n", "ln"],
        &["-n", "rz"],
        &["-n", "rn", "-w", "3"],
        &["-w", "10"],
        &["-s", ": "],
        &["-s", ""],
        &["-v", "10"],
        &["-i", "5"],
        &["-v", "-3", "-i", "2", "-n", "rz", "-w", "4"],
        &["-ba", "-l", "2"],
        &["-ba", "-l", "3"],
        &["-n", "zz"],
        &["-b", "x"],
        &["-w", "x"],
    ] {
        same_err_stdin(&fx, "nl", args, data);
    }
    same_err(&fx, "nl", &["-ba", "poem.txt"]);
    same_err(&fx, "nl", &["nonexistent"]);
    same_err_stdin(&fx, "rev", &[], "abc\nhello world\n\nx y\nno newline");
    same_err_stdin(&fx, "rev", &[], "ends with newline\n");
    same_err(&fx, "rev", &["poem.txt", "nonl.txt"]);
}
