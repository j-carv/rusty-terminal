//! The scope of `rusty.fs` (docs/MODS.md, 9.6, decision D1), as text: a mod with `fs_read`
//! reads inside its own folder and inside the project folder of each open pane (the pane's
//! folder and its parents up to the first one that holds `.git`). A pane outside any project
//! gives only the files right in its folder, not the folders below: a shell left in the home
//! folder must not open the whole home folder. A project whose root is a drive or the home
//! folder counts as no project, for the same reason. The platform canonicalizes paths before
//! they come here and does the reading.

/// The largest file `rusty.fs.read` returns, and the most folders `find_up` climbs.
pub const READ_MAX: u64 = 256 * 1024;
pub const LEVELS_MAX: usize = 32;

/// A path in the form the comparisons use: backslashes, no verbatim prefix, lower case, no
/// trailing separator (except after a bare drive, which keeps none either: `c:`).
pub fn normalize(path: &str) -> String {
    let path = path.replace('/', "\\");
    let path = if let Some(rest) = path.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = path.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        path
    };
    path.trim_end_matches('\\').to_lowercase()
}

/// `path` is `root` or lies under it (both normalized here).
pub fn inside(path: &str, root: &str) -> bool {
    let (path, root) = (normalize(path), normalize(root));
    if root.is_empty() {
        return false;
    }
    path == root
        || path
            .strip_prefix(&root)
            .is_some_and(|r| r.starts_with('\\'))
}

/// The folder above `path`, by text; `None` at a drive or share root.
pub fn parent(path: &str) -> Option<&str> {
    let trimmed = path.trim_end_matches(['\\', '/']);
    let cut = trimmed.rfind(['\\', '/'])?;
    let up = &trimmed[..cut];
    if up.is_empty() || up.ends_with('\\') {
        return None;
    }
    Some(up)
}

/// `from` and its parents, nearest first, up to the first folder `has_git` says holds `.git`
/// (inclusive). Without `.git` within `LEVELS_MAX` folders: only `from`.
pub fn project_chain<'a>(from: &'a str, has_git: &dyn Fn(&str) -> bool) -> Vec<&'a str> {
    let mut chain = Vec::new();
    let mut at = Some(from);
    while let Some(dir) = at {
        if chain.len() >= LEVELS_MAX {
            break;
        }
        chain.push(dir);
        if has_git(dir) {
            return chain;
        }
        at = parent(dir);
    }
    vec![from]
}

/// The project folder of a pane in `cwd`: the last folder of its [`project_chain`].
pub fn project_root<'a>(cwd: &'a str, has_git: &dyn Fn(&str) -> bool) -> &'a str {
    project_chain(cwd, has_git).last().copied().unwrap_or(cwd)
}

/// What a mod may read around one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// The folder and everything below it.
    Tree(String),
    /// The folder itself and the files right in it.
    Flat(String),
}

/// The scope a pane in `cwd` gives: its project folder as a tree, or its own folder flat.
pub fn pane_scope(cwd: &str, has_git: &dyn Fn(&str) -> bool, home: Option<&str>) -> Scope {
    let root = project_root(cwd, has_git);
    let found = root != cwd || has_git(cwd);
    let too_wide = parent(root).is_none() || home.is_some_and(|h| normalize(h) == normalize(root));
    if found && !too_wide {
        Scope::Tree(root.to_string())
    } else {
        Scope::Flat(cwd.to_string())
    }
}

/// `path` lies in one of `scopes`.
pub fn allowed(path: &str, scopes: &[Scope]) -> bool {
    scopes.iter().any(|scope| match scope {
        Scope::Tree(root) => inside(path, root),
        Scope::Flat(dir) => {
            let dir = normalize(dir);
            let path = normalize(path);
            path == dir || parent(&path).is_some_and(|up| up == dir)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_compare_without_case_prefix_or_trailing_separator() {
        assert_eq!(normalize("\\\\?\\C:\\Users\\Ana\\"), "c:\\users\\ana");
        assert_eq!(normalize("C:/x/y"), "c:\\x\\y");
        assert_eq!(normalize("\\\\?\\UNC\\srv\\share"), "\\\\srv\\share");
        assert!(inside("C:\\Proj\\src\\a.rs", "c:\\proj"));
        assert!(inside("c:\\proj", "C:\\Proj\\"));
        assert!(!inside("c:\\project2\\a", "c:\\proj"));
        assert!(!inside("c:\\a", ""));
    }

    #[test]
    fn the_parent_stops_at_the_drive() {
        assert_eq!(parent("c:\\a\\b"), Some("c:\\a"));
        assert_eq!(parent("c:\\a\\b\\"), Some("c:\\a"));
        assert_eq!(parent("c:\\a"), Some("c:"));
        assert_eq!(parent("c:"), None);
        assert_eq!(parent("c:\\"), None);
    }

    #[test]
    fn the_project_goes_up_to_the_folder_with_git() {
        let git = |d: &str| d == "c:\\repo";
        assert_eq!(
            project_chain("c:\\repo\\src\\deep", &git),
            ["c:\\repo\\src\\deep", "c:\\repo\\src", "c:\\repo"]
        );
        assert_eq!(project_root("c:\\repo\\src", &git), "c:\\repo");
        // No `.git` above: only the folder itself.
        assert_eq!(project_chain("c:\\other\\x", &git), ["c:\\other\\x"]);
        assert_eq!(project_root("c:\\other\\x", &git), "c:\\other\\x");
    }

    #[test]
    fn a_pane_outside_a_project_opens_only_its_own_files() {
        let git = |d: &str| d == "c:\\repo" || d == "c:\\users\\ana";
        let home = Some("C:\\Users\\Ana");
        let repo = pane_scope("c:\\repo\\src", &git, home);
        assert_eq!(repo, Scope::Tree("c:\\repo".into()));
        assert!(allowed("c:\\repo\\a\\b.txt", &[repo]));
        // The home folder: its own files, not Documents.
        let flat = pane_scope("c:\\users\\ana", &|_| false, home);
        assert_eq!(flat, Scope::Flat("c:\\users\\ana".into()));
        assert!(allowed(
            "c:\\users\\ana\\.bashrc",
            std::slice::from_ref(&flat)
        ));
        assert!(!allowed(
            "c:\\users\\ana\\documents\\x.txt",
            std::slice::from_ref(&flat)
        ));
        assert!(!allowed("c:\\users\\other.txt", &[flat]));
        // A dotfiles repository in the home folder does not widen it.
        let dots = pane_scope("c:\\users\\ana\\work", &git, home);
        assert_eq!(dots, Scope::Flat("c:\\users\\ana\\work".into()));
        // Nor does `.git` at the root of a drive.
        let drive = pane_scope("c:\\x", &|d| d == "c:", None);
        assert_eq!(drive, Scope::Flat("c:\\x".into()));
    }
}
