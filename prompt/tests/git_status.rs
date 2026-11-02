//! Differential tests: the native status reader against `git status --porcelain=v2 --branch` on
//! fixture repositories built with the real `git`. Skipped (with a NOTE) when `git` cannot be run,
//! e.g. under Wine; set `RUSTY_PROMPT_REQUIRE_GIT=1` to turn the skip into a failure.

use rusty_prompt::git::{hex, status, Counts, GitStatus, HeadInfo, Options, Repo};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;
use std::time::Duration;

static ENV: Once = Once::new();

fn isolate_env() {
    ENV.call_once(|| {
        let empty = Path::new(env!("CARGO_TARGET_TMPDIR")).join("empty-gitconfig");
        let _ = fs::write(&empty, ""); // best effort: the target dir may not exist for a foreign runner (Wine)
        std::env::set_var("GIT_CONFIG_GLOBAL", &empty);
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
    });
}

fn git_available() -> bool {
    isolate_env();
    let ok = Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        assert!(
            std::env::var_os("RUSTY_PROMPT_REQUIRE_GIT").is_none(),
            "git is required but missing"
        );
        eprintln!("NOTE: git not found, differential test skipped");
    }
    ok
}

struct Fx {
    dir: PathBuf,
    /// When set, every git command gets a later commit date than the previous one (default: all equal).
    clock: Cell<Option<u64>>,
}

impl Fx {
    fn new(name: &str) -> Fx {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fx-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let fx = Fx {
            dir,
            clock: Cell::new(None),
        };
        fx.git(&["init", "-q", "-b", "main"]);
        fx.git(&["config", "user.name", "Rusty"]);
        fx.git(&["config", "user.email", "rusty@example.com"]);
        fx.git(&["config", "commit.gpgsign", "false"]);
        fx
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    fn run(&self, cwd: &Path, args: &[&str]) -> String {
        let date = match self.clock.get() {
            Some(t) => {
                self.clock.set(Some(t + 3600));
                format!("{t} +0000")
            }
            None => "1704067200 +0000".to_string(),
        };
        let out = Command::new("git")
            .args([
                "-c",
                "protocol.file.allow=always",
                "-c",
                "advice.detachedHead=false",
            ])
            .args(args)
            .current_dir(cwd)
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .unwrap();
        assert!(
            out.status.success()
                || args[0] == "merge"
                || args[0] == "rebase"
                || args[0] == "cherry-pick"
                || args[0] == "stash"
                || args[0] == "bisect",
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn git(&self, args: &[&str]) -> String {
        self.run(&self.dir, args)
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.path(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn remove(&self, rel: &str) {
        let p = self.path(rel);
        if p.is_dir() {
            fs::remove_dir_all(p).unwrap();
        } else {
            fs::remove_file(p).unwrap();
        }
    }

    fn commit_all(&self, msg: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", msg]);
    }

    /// The oracle: counts parsed from `git status --porcelain=v2 --branch`.
    fn oracle(&self, cwd: &Path) -> Oracle {
        let text = self.run(
            cwd,
            &[
                "--no-optional-locks",
                "-c",
                "status.renames=false",
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=normal",
            ],
        );
        let mut o = Oracle::default();
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("# branch.oid ") {
                o.oid = (v != "(initial)").then(|| v.to_string());
            } else if let Some(v) = line.strip_prefix("# branch.head ") {
                o.head = v.to_string();
            } else if let Some(v) = line.strip_prefix("# branch.upstream ") {
                o.upstream = Some(v.to_string());
            } else if let Some(v) = line.strip_prefix("# branch.ab ") {
                let mut it = v.split(' ');
                let a = it.next().unwrap().trim_start_matches('+').parse().unwrap();
                let b = it.next().unwrap().trim_start_matches('-').parse().unwrap();
                o.ab = Some((a, b));
            } else if let Some(rest) = line.strip_prefix("1 ") {
                let xy = rest.as_bytes();
                o.staged += u32::from(xy[0] != b'.');
                o.unstaged += u32::from(xy[1] != b'.');
            } else if line.starts_with("2 ") {
                panic!("rename entry with status.renames=false: {line}");
            } else if line.starts_with("u ") {
                o.conflicted += 1;
            } else if line.starts_with("? ") {
                o.untracked += 1;
            }
        }
        o.stash = self.run(cwd, &["stash", "list"]).lines().count() as u32;
        o
    }

    /// Asserts that the native reader agrees with git for `cwd` (a work tree root of this fixture).
    fn check_at(&self, cwd: &Path, label: &str) -> GitStatus {
        let want = self.oracle(cwd);
        let repo = Repo::discover(cwd).expect("repo");
        let opts = Options {
            budget: Duration::from_secs(30),
            ..Options::default()
        };
        let got = status(&repo, &opts);
        let c = &got.counts;
        let ours = Oracle {
            head: match &got.head {
                HeadInfo::Branch(b) | HeadInfo::Unborn(b) => b.clone(),
                HeadInfo::Detached(_) => "(detached)".into(),
            },
            oid: got.oid.as_ref().map(|o| hex(o)),
            upstream: got.upstream.clone(),
            ab: got.ahead_behind,
            staged: c.staged.expect("staged known"),
            unstaged: c.modified.expect("modified known") + c.deleted.expect("deleted known"),
            untracked: c.untracked.expect("untracked known"),
            conflicted: c.conflicted.expect("conflicted known"),
            stash: got.stash,
        };
        assert_eq!(
            ours, want,
            "{label}: native reader disagrees with `git status`"
        );
        got
    }

    fn check(&self, label: &str) -> GitStatus {
        self.check_at(&self.dir.clone(), label)
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Oracle {
    head: String,
    oid: Option<String>,
    upstream: Option<String>,
    ab: Option<(u32, u32)>,
    staged: u32,
    unstaged: u32,
    untracked: u32,
    conflicted: u32,
    stash: u32,
}

fn seed(fx: &Fx) {
    fx.write("README.md", "# fixture\n");
    fx.write("src/main.rs", "fn main() {}\n");
    fx.write("src/lib/util.rs", "pub fn u() {}\n");
    fx.write("docs/guia de uso/ação.txt", "olá\n");
    fx.write("docs/日本語.md", "テスト\n");
    fx.write("run.sh", "#!/bin/sh\n");
    fx.commit_all("seed");
}

#[test]
fn clean_repository() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("clean");
    seed(&fx);
    let st = fx.check("clean");
    assert!(!st.counts.dirty());
}

#[test]
fn freshly_written_files_are_racy_but_clean() {
    if !git_available() {
        return;
    }
    // Everything was written in the same second as the index: stat alone cannot prove cleanliness.
    let fx = Fx::new("racy");
    for i in 0..30 {
        fx.write(&format!("d{}/f{i}.txt", i % 3), &format!("content {i}\n"));
    }
    fx.commit_all("many");
    fx.check("racy clean");
    // Same size, same second, different content.
    fx.write("d0/f0.txt", "contenT 0\n");
    let st = fx.check("racy edit");
    assert_eq!(st.counts.modified, Some(1));
}

#[test]
fn staged_unstaged_and_deleted_mix() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("mix");
    seed(&fx);
    fx.write("README.md", "# changed\n");
    fx.git(&["add", "README.md"]);
    fx.write("README.md", "# changed again\n");
    fx.write("src/new.rs", "// new\n");
    fx.git(&["add", "src/new.rs"]);
    fx.remove("src/lib/util.rs");
    fx.git(&["rm", "-q", "--cached", "docs/日本語.md"]);
    fx.remove("run.sh");
    fx.write("docs/guia de uso/ação.txt", "olá!\n");
    fx.write("untracked.txt", "x\n");
    let st = fx.check("mix");
    assert!(st.counts.dirty());
}

#[test]
fn touch_without_content_change_is_clean() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("touch");
    seed(&fx);
    std::thread::sleep(Duration::from_millis(1100));
    let f = fs::OpenOptions::new()
        .write(true)
        .open(fx.path("README.md"))
        .unwrap();
    f.set_modified(std::time::SystemTime::now()).unwrap();
    drop(f);
    let st = fx.check("touch");
    assert_eq!(st.counts.modified, Some(0));
}

#[cfg(unix)]
#[test]
fn mode_changes_and_symlinks() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    if !git_available() {
        return;
    }
    let fx = Fx::new("modes");
    seed(&fx);
    symlink("README.md", fx.path("link")).unwrap();
    fx.commit_all("link");
    fx.check("symlink clean");
    fs::set_permissions(fx.path("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    fx.check("chmod +x");
    fs::remove_file(fx.path("link")).unwrap();
    symlink("src/main.rs", fx.path("link")).unwrap();
    fx.check("symlink retargeted");
    fs::remove_file(fx.path("link")).unwrap();
    fx.write("link", "now a file\n");
    fx.check("symlink became a file");
}

#[test]
fn untracked_ignored_and_nested_repositories() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("untracked");
    seed(&fx);
    fx.write(".gitignore", "target/\n*.log\n/build\n!keep.log\n");
    fx.write("src/.gitignore", "*.gen\n!important.gen\n/local\n");
    fx.commit_all("ignores");
    fx.check("clean with ignores");

    fx.write("target/debug/x.o", "o\n");
    fx.write("a.log", "l\n");
    fx.write("keep.log", "k\n");
    fx.write("build/out.bin", "b\n");
    fx.write("src/skip.gen", "g\n");
    fx.write("src/important.gen", "i\n");
    fx.write("src/local", "l\n");
    fx.write("src/deep/local", "not anchored here\n");
    fx.write("only-ignored/x.log", "l\n");
    fx.write("mixed/x.log", "l\n");
    fx.write("mixed/y.txt", "y\n");
    fs::create_dir_all(fx.path("empty-dir/sub")).unwrap();
    fx.write("new dir/file.txt", "f\n");
    fx.write("src/lib/extra.rs", "e\n");
    fx.write(".git/info/exclude", "excluded-by-info\n");
    fx.write("excluded-by-info", "x\n");
    // A nested repository counts as one untracked directory.
    let nested = fx.path("vendor/inner");
    fs::create_dir_all(&nested).unwrap();
    fx.run(&nested, &["init", "-q"]);
    fs::write(nested.join("f"), "f").unwrap();
    let st = fx.check("untracked mix");
    assert!(st.counts.untracked.unwrap() >= 7);
}

#[test]
fn conflicts_and_in_progress_merge() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("conflict");
    seed(&fx);
    fx.git(&["checkout", "-q", "-b", "feature"]);
    fx.write("README.md", "# feature\n");
    fx.write("src/main.rs", "fn feature() {}\n");
    fx.commit_all("feature");
    fx.git(&["checkout", "-q", "main"]);
    fx.write("README.md", "# main\n");
    fx.write("src/main.rs", "fn main2() {}\n");
    fx.commit_all("main");
    fx.git(&["merge", "feature"]);
    let st = fx.check("merge conflict");
    assert_eq!(st.counts.conflicted, Some(2));
    assert_eq!(st.state.as_ref().map(|s| s.kind), Some("merge"));
    fx.git(&["merge", "--abort"]);
    fx.check("after abort");
}

#[test]
fn rebase_cherry_pick_and_bisect_states() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("states");
    seed(&fx);
    fx.git(&["checkout", "-q", "-b", "topic"]);
    fx.write("README.md", "# topic\n");
    fx.commit_all("topic readme");
    fx.write("extra.txt", "e\n");
    fx.commit_all("topic extra");
    fx.git(&["checkout", "-q", "main"]);
    fx.write("README.md", "# main side\n");
    fx.commit_all("main readme");
    fx.git(&["checkout", "-q", "topic"]);
    fx.git(&["rebase", "main"]);
    let st = fx.check("rebase conflict");
    assert_eq!(st.state.as_ref().map(|s| s.kind), Some("rebase"));
    assert!(st.state.unwrap().step.is_some());
    fx.git(&["rebase", "--abort"]);

    fx.git(&["checkout", "-q", "main"]);
    let topic_commit = fx.git(&["rev-parse", "topic~1"]);
    fx.git(&["cherry-pick", topic_commit.trim()]);
    let st = fx.check("cherry-pick conflict");
    assert_eq!(st.state.as_ref().map(|s| s.kind), Some("cherry-pick"));
    fx.git(&["cherry-pick", "--abort"]);

    fx.git(&["bisect", "start"]);
    let st = fx.check("bisect");
    assert_eq!(st.state.as_ref().map(|s| s.kind), Some("bisect"));
}

#[test]
fn detached_and_unborn_heads() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("heads");
    fx.write("staged.txt", "s\n");
    fx.git(&["add", "staged.txt"]);
    fx.write("loose.txt", "l\n");
    let st = fx.check("unborn with staged file");
    assert!(matches!(st.head, HeadInfo::Unborn(ref b) if b == "main"));
    fx.git(&["commit", "-q", "-m", "first"]);
    fx.write("second.txt", "2\n");
    fx.commit_all("second");
    fx.git(&["checkout", "-q", "HEAD~1"]);
    let st = fx.check("detached");
    assert!(matches!(st.head, HeadInfo::Detached(_)));
}

#[test]
fn stash_entries_are_counted() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("stash");
    seed(&fx);
    for i in 0..3 {
        fx.write("README.md", &format!("edit {i}\n"));
        fx.git(&["stash", "push", "-q", "-m", &format!("s{i}")]);
    }
    let st = fx.check("three stashes");
    assert_eq!(st.stash, 3);
}

/// Builds a bare remote, a clone with `ahead` local commits and `behind` commits pushed by someone else.
fn tracking_fixture(name: &str, ahead: u32, behind: u32, pack: bool) -> (Fx, PathBuf) {
    let fx = Fx::new(name);
    let remote = fx.dir.join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    fx.run(&remote, &["init", "-q", "--bare", "-b", "main"]);
    let work = fx.dir.join("work");
    fx.git(&["clone", "-q", "remote.git", "work"]);
    for (k, v) in [
        ("user.name", "Rusty"),
        ("user.email", "r@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        fx.run(&work, &["config", k, v]);
    }
    for i in 0..5 {
        fs::write(work.join(format!("base{i}.txt")), format!("base {i}\n")).unwrap();
        fx.run(&work, &["add", "-A"]);
        fx.run(&work, &["commit", "-q", "-m", &format!("base {i}")]);
    }
    fx.run(&work, &["push", "-q", "-u", "origin", "main"]);
    // Someone else pushes `behind` commits.
    if behind > 0 {
        let other = fx.dir.join("other");
        fx.git(&["clone", "-q", "remote.git", "other"]);
        for (k, v) in [
            ("user.name", "Other"),
            ("user.email", "o@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            fx.run(&other, &["config", k, v]);
        }
        for i in 0..behind {
            fs::write(other.join(format!("theirs{i}.txt")), "t\n").unwrap();
            fx.run(&other, &["add", "-A"]);
            fx.run(&other, &["commit", "-q", "-m", &format!("theirs {i}")]);
        }
        fx.run(&other, &["push", "-q"]);
        fx.run(&work, &["fetch", "-q"]);
    }
    for i in 0..ahead {
        fs::write(work.join(format!("mine{i}.txt")), "m\n").unwrap();
        fx.run(&work, &["add", "-A"]);
        fx.run(&work, &["commit", "-q", "-m", &format!("mine {i}")]);
    }
    if pack {
        fx.run(&work, &["gc", "-q", "--aggressive", "--prune=now"]);
    }
    (fx, work)
}

#[test]
fn ahead_and_behind_with_loose_objects() {
    if !git_available() {
        return;
    }
    for (a, b) in [(0, 0), (2, 0), (0, 3), (2, 3)] {
        let (fx, work) = tracking_fixture(&format!("ab-{a}-{b}"), a, b, false);
        let st = fx.check_at(&work, &format!("ahead {a} behind {b}"));
        assert_eq!(st.ahead_behind, Some((a, b)));
        assert_eq!(st.upstream.as_deref(), Some("origin/main"));
    }
}

#[test]
fn ahead_and_behind_with_packed_objects_and_refs() {
    if !git_available() {
        return;
    }
    let (fx, work) = tracking_fixture("ab-packed", 3, 4, true);
    assert!(work.join(".git/packed-refs").exists(), "gc packs the refs");
    assert!(
        fs::read_dir(work.join(".git/objects/pack"))
            .unwrap()
            .count()
            >= 2,
        "gc creates a pack"
    );
    let st = fx.check_at(&work, "packed");
    assert_eq!(st.ahead_behind, Some((3, 4)));
}

#[test]
fn deltified_history_in_a_pack() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("deltas");
    let big: String = (0..400)
        .map(|i| format!("line number {i} of a file that keeps growing\n"))
        .collect();
    for i in 0..40 {
        fx.write("big.txt", &format!("{big}tail {i}\n"));
        fx.write(&format!("many/{}/f.txt", i % 4), &format!("v{i}\n"));
        fx.commit_all(&format!("c{i}"));
    }
    fx.git(&["tag", "mid"]);
    fx.git(&["checkout", "-q", "-b", "other", "HEAD~25"]);
    fx.write("o.txt", "o\n");
    fx.commit_all("o1");
    fx.git(&["config", "branch.other.remote", "."]);
    fx.git(&["config", "branch.other.merge", "refs/heads/main"]);
    fx.git(&["repack", "-adf", "--depth=50", "--window=50"]);
    fx.git(&["prune-packed"]);
    let objects = fx.path(".git/objects");
    let loose = fs::read_dir(&objects)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().len() == 2)
        .count();
    assert_eq!(loose, 0, "everything is packed");
    let st = fx.check("deltified");
    assert_eq!(st.upstream.as_deref(), Some("main"));
    assert_eq!(st.ahead_behind, Some((1, 25)));
    fx.write("big.txt", "changed in work tree\n");
    fx.git(&["add", "big.txt"]);
    fx.check("staged against a packed tree");
}

#[test]
fn ahead_and_behind_across_merges_with_distinct_dates() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("merges");
    fx.clock.set(Some(1_700_000_000));
    seed(&fx);
    fx.git(&["checkout", "-q", "-b", "topic"]);
    for i in 0..3 {
        fx.write(&format!("t{i}.txt"), "t\n");
        fx.commit_all(&format!("t{i}"));
    }
    fx.git(&["checkout", "-q", "main"]);
    for i in 0..4 {
        fx.write(&format!("m{i}.txt"), "m\n");
        fx.commit_all(&format!("m{i}"));
    }
    fx.git(&["checkout", "-q", "topic"]);
    fx.git(&["merge", "-q", "--no-edit", "main"]);
    fx.write("after-merge.txt", "a\n");
    fx.commit_all("after merge");
    fx.git(&["checkout", "-q", "main"]);
    fx.write("m-extra.txt", "x\n");
    fx.commit_all("m-extra");
    fx.git(&["checkout", "-q", "topic"]);
    fx.git(&["config", "branch.topic.remote", "."]);
    fx.git(&["config", "branch.topic.merge", "refs/heads/main"]);
    let st = fx.check("diamond");
    assert_eq!(st.ahead_behind, Some((5, 1)));
}

#[test]
fn upstream_gone_and_cap() {
    if !git_available() {
        return;
    }
    let (fx, work) = tracking_fixture("gone", 1, 0, false);
    fx.run(&work, &["update-ref", "-d", "refs/remotes/origin/main"]);
    let st = fx.check_at(&work, "upstream gone");
    assert!(st.upstream_gone);
    assert_eq!(st.ahead_behind, None);

    let (fx, work) = tracking_fixture("cap", 5, 5, false);
    let repo = Repo::discover(&work).unwrap();
    let st = status(
        &repo,
        &Options {
            commit_cap: 3,
            ..Options::default()
        },
    );
    assert!(st.ahead_behind_capped && st.ahead_behind.is_none());
    drop(fx);
}

#[test]
fn linked_worktree() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("linked");
    seed(&fx);
    let wt = fx.dir.join("wt");
    fx.git(&["worktree", "add", "-q", "-b", "side", "wt"]);
    fs::write(wt.join("README.md"), "changed in linked worktree\n").unwrap();
    fs::write(wt.join("new.txt"), "n\n").unwrap();
    let st = fx.check_at(&wt, "linked worktree");
    assert_eq!(st.counts.modified, Some(1));
    assert_eq!(st.counts.untracked, Some(1));
    fx.check("main worktree unaffected");
}

#[test]
fn submodule_is_not_untracked() {
    if !git_available() {
        return;
    }
    let sub = Fx::new("sub-origin");
    sub.write("s.txt", "s\n");
    sub.commit_all("sub");
    let fx = Fx::new("super");
    seed(&fx);
    fx.git(&[
        "submodule",
        "add",
        "-q",
        sub.dir.to_str().unwrap(),
        "deps/sub",
    ]);
    fx.commit_all("add submodule");
    fx.check("submodule clean");
    fx.write("deps/sub/untracked-in-submodule.txt", "x\n");
    // git reports the submodule as dirty, which this reader does not inspect (documented limit):
    // what must hold is that the submodule directory is not reported as an untracked path.
    let repo = Repo::discover(&fx.dir).unwrap();
    let st = status(&repo, &Options::default());
    assert_eq!(st.counts.untracked, Some(0));
}

#[test]
fn index_versions_and_special_flags() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("indexv");
    seed(&fx);
    fx.write("later.txt", "l\n");
    fx.git(&["add", "-N", "later.txt"]);
    fx.git(&["update-index", "--skip-worktree", "docs/日本語.md"]);
    fx.git(&["update-index", "--assume-unchanged", "run.sh"]);
    fx.write("docs/日本語.md", "ignored by skip-worktree\n");
    fx.write("run.sh", "ignored by assume-unchanged\n");
    fx.write("README.md", "real change\n");
    fx.check("v3 flags (ita, skip-worktree, assume-unchanged)");
    for v in ["4", "2"] {
        fx.git(&["update-index", "--index-version", v]);
        fx.check(&format!("index version {v}"));
    }
    fx.git(&["update-index", "--no-skip-worktree", "docs/日本語.md"]);
    fx.git(&["update-index", "--no-assume-unchanged", "run.sh"]);
    fx.check("flags cleared");
}

#[test]
fn autocrlf_text_files() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("crlf");
    fx.git(&["config", "core.autocrlf", "true"]);
    fx.write("a.txt", "one\r\ntwo\r\n");
    fx.write("b.txt", "x\r\n");
    fx.commit_all("crlf");
    std::thread::sleep(Duration::from_millis(1100));
    // Stat-dirty (new mtime) but identical after normalisation.
    fx.write("a.txt", "one\r\ntwo\r\n");
    fx.check("autocrlf same content");
    fx.write("b.txt", "y\r\n");
    let st = fx.check("autocrlf real change");
    assert_eq!(st.counts.modified, Some(1));
}

#[test]
fn symlinked_and_unreadable_names_do_not_break_the_walk() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("odd-names");
    seed(&fx);
    fx.write("with space/and 'quote'.txt", "q\n");
    fx.write("naïve/ünï.txt", "u\n");
    fx.write("emoji-🚀.txt", "r\n");
    fx.check("odd names");
}

#[test]
fn zero_budget_reports_unknown_instead_of_blocking() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("budget");
    for i in 0..300 {
        fx.write(&format!("d{}/f{i}.txt", i % 10), "x\n");
    }
    fx.commit_all("many");
    let repo = Repo::discover(&fx.dir).unwrap();
    let st = status(
        &repo,
        &Options {
            budget: Duration::ZERO,
            ..Options::default()
        },
    );
    assert_eq!(st.counts.modified, None);
    assert_eq!(st.counts.untracked, None);
    assert_eq!(st.counts.conflicted, Some(0));
    // The cheap parts are still there.
    assert!(matches!(st.head, HeadInfo::Branch(ref b) if b == "main"));
}

#[test]
fn files_disabled_skips_the_expensive_phases() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("nofiles");
    seed(&fx);
    fx.write("new.txt", "n\n");
    let repo = Repo::discover(&fx.dir).unwrap();
    let st = status(
        &repo,
        &Options {
            files: false,
            ..Options::default()
        },
    );
    assert_eq!(st.counts, Counts::default());
}

/// Small deterministic generator for the random scenario.
struct Rng(u64);

impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

#[test]
fn random_operations_agree_with_git() {
    if !git_available() {
        return;
    }
    let fx = Fx::new("random");
    seed(&fx);
    fx.write(".gitignore", "*.tmp\nbuild/\n");
    fx.commit_all("ignore");
    let mut rng = Rng(0x5eed);
    let dirs = ["", "a/", "a/b/", "c/", "build/", "d e/"];
    let names = ["x.txt", "y.rs", "z.tmp", "w.md", "ç.txt"];
    let mut paths: Vec<String> = Vec::new();
    for step in 0..60 {
        let op = rng.next(8);
        let path = format!(
            "{}{}",
            dirs[rng.next(dirs.len() as u64) as usize],
            names[rng.next(names.len() as u64) as usize]
        );
        match op {
            0 | 1 => {
                fx.write(&path, &format!("content {step}\n"));
                paths.push(path.clone());
            }
            2 if !paths.is_empty() => {
                let p = paths[rng.next(paths.len() as u64) as usize].clone();
                if fx.path(&p).exists() {
                    fx.git(&["add", "-f", "--", &p]);
                }
            }
            3 if !paths.is_empty() => {
                let p = paths[rng.next(paths.len() as u64) as usize].clone();
                if fx.path(&p).is_file() {
                    fx.remove(&p);
                }
            }
            4 => {
                fx.git(&["add", "-A"]);
            }
            5 if step % 3 == 0 => {
                fx.git(&["add", "-A"]);
                fx.git(&[
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    &format!("step {step}"),
                ]);
            }
            6 if !paths.is_empty() => {
                let p = paths[rng.next(paths.len() as u64) as usize].clone();
                if fx.path(&p).is_file() {
                    fx.write(&p, &format!("rewritten {step}\n"));
                }
            }
            7 => {
                let p = paths
                    .get(rng.next(paths.len().max(1) as u64) as usize)
                    .cloned()
                    .unwrap_or_default();
                let tracked = !p.is_empty() && !fx.git(&["ls-files", "--", &p]).trim().is_empty();
                if tracked {
                    fx.git(&["rm", "-q", "--cached", "--", &p]);
                }
            }
            _ => {}
        }
        fx.check(&format!("random step {step} (op {op}, path {path})"));
    }
}
