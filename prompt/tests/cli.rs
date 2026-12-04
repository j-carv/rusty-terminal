//! End-to-end tests of the `rusty-prompt` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs the binary with an isolated Rusty home and no colour unless the test asks for it.
fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rusty-prompt"))
        .args(args)
        .env("RUSTY_HOME", home)
        .env_remove("RUSTY_PROMPT_THEME")
        .env_remove("RUSTY_PROMPT_CONFIG")
        .env_remove("RUSTY_PROMPT_NO_GIT")
        .env_remove("NO_COLOR")
        .env_remove("VIRTUAL_ENV")
        .env_remove("VIRTUAL_ENV_PROMPT")
        .env_remove("CONDA_DEFAULT_ENV")
        .output()
        .expect("spawn rusty-prompt")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn strip(s: &str) -> String {
    rusty_prompt::width::strip_ansi(s)
}

#[test]
fn print_shows_path_status_duration_and_prompt_char() {
    let home = scratch("print");
    let cwd = home.join("proj");
    fs::create_dir_all(&cwd).unwrap();
    let o = run(
        &home,
        &[
            "print",
            "--theme",
            "minimal",
            "--color",
            "none",
            "--no-git",
            "--status",
            "3",
            "--duration-ms",
            "5000",
            "--cwd",
            cwd.to_str().unwrap(),
        ],
    );
    assert!(o.status.success());
    let out = stdout(&o);
    assert!(out.contains("proj"), "{out:?}");
    assert!(
        out.contains("\u{2717} 3") && out.contains("5.0s"),
        "{out:?}"
    );
    assert!(out.ends_with("\u{276f} "), "{out:?}");
    assert!(!out.contains('\u{1b}'));
}

#[test]
fn print_with_color_emits_truecolor_escapes() {
    let home = scratch("color");
    let o = run(
        &home,
        &[
            "print",
            "--no-git",
            "--cwd",
            home.to_str().unwrap(),
            "--width",
            "80",
        ],
    );
    let out = stdout(&o);
    assert!(out.contains("\u{1b}[") && out.contains("38;2;"), "{out:?}");
    assert!(
        out.ends_with("\u{1b}[0m "),
        "the prompt ends with a reset and a space: {out:?}"
    );
}

#[test]
fn no_color_environment_variable_is_honoured() {
    let home = scratch("nocolor");
    let o = Command::new(env!("CARGO_BIN_EXE_rusty-prompt"))
        .args(["print", "--no-git", "--cwd", home.to_str().unwrap()])
        .env("RUSTY_HOME", &home)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(!stdout(&o).contains('\u{1b}'));
}

#[test]
fn bash_and_zsh_output_wraps_escapes() {
    let home = scratch("shells");
    let cwd = home.to_str().unwrap();
    let bash = stdout(&run(
        &home,
        &["print", "--no-git", "--shell", "bash", "--cwd", cwd],
    ));
    assert!(
        bash.contains("\\[\u{1b}[") && bash.contains("m\\]"),
        "{bash:?}"
    );
    let zsh = stdout(&run(
        &home,
        &["print", "--no-git", "--shell", "zsh", "--cwd", cwd],
    ));
    assert!(zsh.contains("%{\u{1b}[") && zsh.contains("m%}"), "{zsh:?}");
}

#[test]
fn transient_prompt_is_just_the_char() {
    let home = scratch("transient");
    let o = run(
        &home,
        &[
            "print",
            "--transient",
            "--color",
            "none",
            "--theme",
            "rusty",
        ],
    );
    assert_eq!(stdout(&o), "\u{276f} ");
}

#[test]
fn unknown_theme_falls_back_and_warns_on_stderr() {
    let home = scratch("badtheme");
    let o = run(
        &home,
        &[
            "print",
            "--theme",
            "nope",
            "--no-git",
            "--color",
            "none",
            "--cwd",
            home.to_str().unwrap(),
        ],
    );
    assert!(
        o.status.success(),
        "a broken theme must never break the prompt"
    );
    assert!(String::from_utf8_lossy(&o.stderr).contains("unknown theme `nope`"));
    assert!(stdout(&o).contains('\u{276f}'));
}

#[test]
fn bad_flags_exit_with_status_two() {
    let home = scratch("badflags");
    for args in [
        &["print", "--status", "x"][..],
        &["print", "--bogus"],
        &["nonsense"],
        &[],
    ] {
        let o = run(&home, args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(!o.stderr.is_empty());
    }
}

#[test]
fn prompt_ini_selects_theme_and_overrides_single_keys() {
    let home = scratch("ini");
    fs::write(
        home.join("prompt.ini"),
        "[prompt]\ntheme = \"minimal\"\ngit = false\n[path]\nmax_length = 10\nicon = \">>\"\n",
    )
    .unwrap();
    let deep = home.join("a").join("bbbbbbbb").join("cccccccc");
    fs::create_dir_all(&deep).unwrap();
    let o = run(
        &home,
        &["print", "--color", "none", "--cwd", deep.to_str().unwrap()],
    );
    let out = strip(&stdout(&o));
    assert!(out.contains(">> "), "icon override applied: {out:?}");
    assert!(
        out.contains("cccccccc") && !out.contains("bbbbbbbb"),
        "max_length override applied: {out:?}"
    );
    assert_eq!(out.lines().count(), 1, "minimal theme is one line: {out:?}");
}

#[test]
fn environment_variable_beats_the_config_file() {
    let home = scratch("envtheme");
    fs::write(home.join("prompt.ini"), "[prompt]\ntheme = \"minimal\"\n").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_rusty-prompt"))
        .args([
            "print",
            "--no-git",
            "--color",
            "none",
            "--first",
            "--cwd",
            home.to_str().unwrap(),
            "--width",
            "60",
        ])
        .env("RUSTY_HOME", &home)
        .env("RUSTY_PROMPT_THEME", "full")
        .output()
        .unwrap();
    assert!(
        stdout(&o).contains('\n'),
        "full draws two lines: {:?}",
        stdout(&o)
    );
}

#[test]
fn themes_lists_builtin_and_user_themes() {
    let home = scratch("themes");
    fs::create_dir_all(home.join("themes")).unwrap();
    fs::write(
        home.join("themes/mine.theme"),
        "[theme]\ndescription = \"Mine\"\nleft = \"path\"\n",
    )
    .unwrap();
    let out = stdout(&run(&home, &["themes"]));
    for name in ["rusty", "quiet", "full", "powerline", "minimal"] {
        assert!(out.contains(name), "{out}");
    }
    assert!(
        out.contains("mine") && out.contains("user") && out.contains("Mine"),
        "{out}"
    );
    assert!(
        out.lines().any(|l| l.starts_with("* rusty")),
        "default marked: {out}"
    );
    // A user theme can be used by name.
    let o = run(
        &home,
        &[
            "print",
            "--theme",
            "mine",
            "--no-git",
            "--color",
            "none",
            "--cwd",
            home.to_str().unwrap(),
        ],
    );
    assert!(
        strip(&stdout(&o)).contains("themes")
            || stdout(&o).contains(home.file_name().unwrap().to_str().unwrap())
    );
}

#[test]
fn preview_renders_a_session_for_one_theme_or_all() {
    let home = scratch("preview");
    let one = stdout(&run(
        &home,
        &["preview", "--theme", "minimal", "--color", "none"],
    ));
    assert!(one.contains("git status -sb") && one.contains("cargo tset"));
    assert!(!one.contains("minimal"), "no heading in the session: {one}");
    let all = stdout(&run(
        &home,
        &["preview", "--all", "--color", "none", "--width", "90"],
    ));
    for name in ["rusty", "quiet", "full", "powerline", "minimal"] {
        assert!(all.contains(&format!("\u{2500}\u{2500} {name}")), "{all}");
    }
}

#[test]
fn z_remembers_ranks_and_forgets() {
    let home = scratch("z");
    let a = home.join("work").join("alpha");
    let b = home.join("work").join("beta");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let (a_s, b_s) = (a.to_str().unwrap(), b.to_str().unwrap());
    for _ in 0..3 {
        assert!(run(&home, &["z", "add", a_s]).status.success());
    }
    assert!(run(&home, &["z", "add", b_s]).status.success());
    let q = run(&home, &["z", "query", "work"]);
    assert_eq!(stdout(&q).trim(), a_s, "the more visited directory wins");
    assert_eq!(stdout(&run(&home, &["z", "query", "bet"])).trim(), b_s);
    assert_eq!(
        run(&home, &["z", "query", "nothing-matches"]).status.code(),
        Some(1)
    );
    let list = stdout(&run(&home, &["z", "list"]));
    assert!(
        list.lines().count() == 2 && list.lines().next().unwrap().ends_with(a_s),
        "{list}"
    );
    assert!(run(&home, &["z", "remove", a_s]).status.success());
    assert_eq!(run(&home, &["z", "remove", a_s]).status.code(), Some(1));
    assert_eq!(stdout(&run(&home, &["z", "query", "work"])).trim(), b_s);
}

#[test]
fn z_query_skips_directories_that_no_longer_exist() {
    let home = scratch("zgone");
    let live = home.join("live");
    fs::create_dir_all(&live).unwrap();
    let gone = home.join("gone");
    for _ in 0..5 {
        run(&home, &["z", "add", gone.to_str().unwrap()]);
    }
    run(&home, &["z", "add", live.to_str().unwrap()]);
    assert_eq!(
        stdout(&run(&home, &["z", "query", "o"])).trim(),
        live.to_str().unwrap()
    );
}

#[test]
fn print_zadd_records_the_directory_but_not_home() {
    let home = scratch("zadd");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    run(
        &home,
        &[
            "print",
            "--no-git",
            "--zadd",
            "--cwd",
            proj.to_str().unwrap(),
        ],
    );
    let list = stdout(&run(&home, &["z", "list"]));
    assert!(list.contains("proj"), "{list}");
    let root_only = scratch("zadd-root");
    run(
        &root_only,
        &[
            "print",
            "--no-git",
            "--zadd",
            "--cwd",
            if cfg!(windows) { "C:\\" } else { "/" },
        ],
    );
    assert_eq!(stdout(&run(&root_only, &["z", "list"])), "");
}

#[test]
fn git_segment_reads_a_real_repository() {
    if !Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("NOTE: git not found, test skipped");
        return;
    }
    let home = scratch("gitprint");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", home.join("none"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "trunk"]);
    fs::write(repo.join("a.txt"), "a").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "first"]);
    fs::write(repo.join("a.txt"), "b").unwrap();
    fs::write(repo.join("new.txt"), "n").unwrap();
    let o = run(
        &home,
        &[
            "print",
            "--theme",
            "minimal",
            "--color",
            "none",
            "--cwd",
            repo.to_str().unwrap(),
        ],
    );
    let out = stdout(&o);
    assert!(out.contains("trunk ~1 ?1"), "{out:?}");
}
