//! `rusty-prompt` command line (the subcommands grow with the milestone; see `docs/PROMPT.md`).

use rusty_prompt::git::{self, hex, HeadInfo, Options, Repo};
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("status") => debug_git(&args[1..]),
        _ => {
            eprintln!(
                "usage: rusty-prompt status [path] [--no-files] [--no-untracked] [--threads N]"
            );
            std::process::exit(2);
        }
    }
}

/// `rusty-prompt status [path]`: prints what the prompt would know about the repository and how long it took.
fn debug_git(args: &[String]) {
    let mut opts = Options::default();
    let mut path = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--no-files" => opts.files = false,
            "--no-untracked" => opts.untracked = false,
            "--threads" => opts.threads = it.next().and_then(|v| v.parse().ok()).unwrap_or(1),
            _ => path = Some(a),
        }
    }
    let start = path.map_or_else(
        || std::env::current_dir().unwrap_or_default(),
        PathBuf::from,
    );
    let t0 = Instant::now();
    let Some(repo) = Repo::discover(&start) else {
        println!("not a git repository");
        return;
    };
    let st = git::status(&repo, &opts);
    let head = match &st.head {
        HeadInfo::Branch(b) => format!("branch {b}"),
        HeadInfo::Unborn(b) => format!("unborn {b}"),
        HeadInfo::Detached(o) => format!("detached {}", &hex(o)[..7]),
    };
    let n = |v: Option<u32>| v.map_or("?".to_string(), |v| v.to_string());
    println!(
        "{head} upstream={:?} ahead_behind={:?} state={:?} stash={}",
        st.upstream, st.ahead_behind, st.state, st.stash
    );
    let c = &st.counts;
    println!(
        "staged={} modified={} deleted={} untracked={} conflicted={}",
        n(c.staged),
        n(c.modified),
        n(c.deleted),
        n(c.untracked),
        n(c.conflicted)
    );
    println!("elapsed {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);
}
