//! Reading refs: HEAD, loose refs and `packed-refs`.

use super::{parse_oid, Oid, Repo};
use std::fs;

/// What HEAD points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    /// `ref: refs/heads/<name>` (the branch may not exist yet).
    Symbolic(String),
    /// A commit id (detached HEAD).
    Detached(Oid),
}

/// Reads `HEAD` from the worktree's git dir.
pub fn read_head(repo: &Repo) -> Option<Head> {
    let text = fs::read_to_string(repo.git_dir.join("HEAD")).ok()?;
    let text = text.trim();
    match text.strip_prefix("ref:") {
        Some(name) => Some(Head::Symbolic(name.trim().to_string())),
        None => parse_oid(text).map(Head::Detached),
    }
}

/// Resolves a full ref name (`refs/heads/main`, `HEAD`, `refs/stash`) to an object id, following
/// symbolic refs.
pub fn resolve(repo: &Repo, name: &str) -> Option<Oid> {
    let mut name = name.to_string();
    for _ in 0..8 {
        match read_one(repo, &name)? {
            Value::Oid(oid) => return Some(oid),
            Value::Symbolic(next) => name = next,
        }
    }
    None
}

enum Value {
    Oid(Oid),
    Symbolic(String),
}

fn read_one(repo: &Repo, name: &str) -> Option<Value> {
    if name == "HEAD" {
        return match read_head(repo)? {
            Head::Detached(oid) => Some(Value::Oid(oid)),
            Head::Symbolic(n) => Some(Value::Symbolic(n)),
        };
    }
    for dir in [&repo.git_dir, &repo.common_dir] {
        if let Ok(text) = fs::read_to_string(dir.join(name)) {
            let text = text.trim();
            return match text.strip_prefix("ref:") {
                Some(n) => Some(Value::Symbolic(n.trim().to_string())),
                None => parse_oid(text).map(Value::Oid),
            };
        }
        if repo.git_dir == repo.common_dir {
            break;
        }
    }
    packed(repo, name).map(Value::Oid)
}

/// Looks `name` up in `packed-refs`.
fn packed(repo: &Repo, name: &str) -> Option<Oid> {
    let text = fs::read_to_string(repo.common_dir.join("packed-refs")).ok()?;
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with('^'))
        .find_map(|l| {
            let (sha, n) = l.split_once(' ')?;
            if n == name {
                parse_oid(sha)
            } else {
                None
            }
        })
}

/// Number of stash entries (lines of the stash reflog; 1 if only a packed `refs/stash` exists).
pub fn stash_count(repo: &Repo) -> u32 {
    match fs::read(repo.common_dir.join("logs").join("refs").join("stash")) {
        Ok(bytes) => bytes.iter().filter(|&&b| b == b'\n').count() as u32,
        Err(_) => u32::from(packed(repo, "refs/stash").is_some()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fake_repo(name: &str) -> Repo {
        let root: PathBuf =
            std::env::temp_dir().join(format!("rusty-prompt-refs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".git/refs/heads")).unwrap();
        Repo {
            git_dir: root.join(".git"),
            common_dir: root.join(".git"),
            work_tree: root,
        }
    }

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";

    #[test]
    fn head_branch_and_detached() {
        let r = fake_repo("head");
        fs::write(r.git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(
            read_head(&r),
            Some(Head::Symbolic("refs/heads/main".into()))
        );
        fs::write(r.git_dir.join("HEAD"), format!("{A}\n")).unwrap();
        assert_eq!(read_head(&r), Some(Head::Detached(parse_oid(A).unwrap())));
        let _ = fs::remove_dir_all(&r.work_tree);
    }

    #[test]
    fn loose_then_packed_and_symbolic() {
        let r = fake_repo("resolve");
        fs::write(r.git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(r.git_dir.join("refs/heads/main"), format!("{A}\n")).unwrap();
        fs::write(
            r.git_dir.join("packed-refs"),
            format!("# pack-refs with: peeled fully-peeled sorted \n{B} refs/remotes/origin/main\n^{A}\n{B} refs/heads/old\n"),
        )
        .unwrap();
        assert_eq!(resolve(&r, "HEAD"), parse_oid(A));
        assert_eq!(resolve(&r, "refs/remotes/origin/main"), parse_oid(B));
        assert_eq!(resolve(&r, "refs/heads/old"), parse_oid(B));
        assert_eq!(resolve(&r, "refs/heads/nope"), None);
        let _ = fs::remove_dir_all(&r.work_tree);
    }

    #[test]
    fn stash_counts_reflog_lines() {
        let r = fake_repo("stash");
        assert_eq!(stash_count(&r), 0);
        fs::create_dir_all(r.git_dir.join("logs/refs")).unwrap();
        fs::write(r.git_dir.join("logs/refs/stash"), "a\nb\nc\n").unwrap();
        assert_eq!(stash_count(&r), 3);
        let _ = fs::remove_dir_all(&r.work_tree);
    }
}
