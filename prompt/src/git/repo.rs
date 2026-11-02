//! Finding the repository that contains a directory.

use std::fs;
use std::path::{Path, PathBuf};

/// A located repository.
#[derive(Debug, Clone)]
pub struct Repo {
    /// Per-worktree git dir (`.git`, or `.git/worktrees/<name>` for linked worktrees).
    pub git_dir: PathBuf,
    /// Directory holding objects, packed refs, config and shared refs.
    pub common_dir: PathBuf,
    /// Root of the working tree.
    pub work_tree: PathBuf,
}

impl Repo {
    /// Walks up from `start` looking for `.git` (a directory, or a file with `gitdir: <path>`).
    pub fn discover(start: &Path) -> Option<Repo> {
        let mut dir = start.to_path_buf();
        for _ in 0..256 {
            if let Some(repo) = Repo::at(&dir) {
                return Some(repo);
            }
            if !dir.pop() {
                return None;
            }
        }
        None
    }

    /// The repository whose working tree root is exactly `dir`, if any.
    pub fn at(dir: &Path) -> Option<Repo> {
        let dot_git = dir.join(".git");
        let meta = fs::metadata(&dot_git).ok()?;
        let git_dir = if meta.is_dir() {
            dot_git
        } else {
            let text = fs::read_to_string(&dot_git).ok()?;
            let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
            let p = Path::new(target);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                dir.join(p)
            }
        };
        if !git_dir.join("HEAD").is_file() {
            return None;
        }
        let common_dir = match fs::read_to_string(git_dir.join("commondir")) {
            Ok(text) => {
                let p = Path::new(text.trim());
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    git_dir.join(p)
                }
            }
            Err(_) => git_dir.clone(),
        };
        Some(Repo {
            git_dir,
            common_dir,
            work_tree: dir.to_path_buf(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("rusty-prompt-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn discovers_from_a_subdirectory() {
        let root = scratch("discover");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(root.join("a/b")).unwrap();
        let repo = Repo::discover(&root.join("a/b")).unwrap();
        assert_eq!(repo.work_tree, root);
        assert_eq!(repo.git_dir, root.join(".git"));
        assert_eq!(repo.common_dir, repo.git_dir);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn follows_gitdir_files_and_commondir() {
        let root = scratch("gitfile");
        let main = root.join("main/.git");
        let wt = main.join("worktrees/w1");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join("HEAD"), "ref: refs/heads/w1\n").unwrap();
        fs::write(wt.join("commondir"), "../..\n").unwrap();
        fs::create_dir_all(root.join("w1")).unwrap();
        fs::write(root.join("w1/.git"), format!("gitdir: {}\n", wt.display())).unwrap();
        let repo = Repo::discover(&root.join("w1")).unwrap();
        assert_eq!(repo.git_dir, wt);
        assert_eq!(repo.common_dir, wt.join("../.."));
        assert_eq!(repo.work_tree, root.join("w1"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn plain_directories_are_not_repos() {
        let root = scratch("none");
        assert!(Repo::at(&root).is_none());
        let _ = fs::remove_dir_all(&root);
    }
}
