//! `rusty.fs.*` (docs/MODS.md, 9.6): read-only access to files for mods with `fs_read`, inside
//! the scope of decision D1 (`core::mods::fs`). Paths are canonicalized (links and junctions
//! resolved) before the scope is checked, so a link cannot lead out of it.

use super::State;
use crate::core::mods::fs::{self, Scope, LEVELS_MAX, READ_MAX};
use crate::core::mods::value::Value;
use std::path::{Path, PathBuf};

type Answer = Result<Value, String>;

const OUTSIDE: &str = "outside the allowed folders";

/// The path without the verbatim prefix `canonicalize` adds.
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        text.into_owned()
    }
}

/// A folder as text, made usable for a join (`c:` alone means "the current folder of c:").
fn folder(dir: &str) -> PathBuf {
    if dir.ends_with(':') {
        PathBuf::from(format!("{dir}\\"))
    } else {
        PathBuf::from(dir)
    }
}

fn has_git(dir: &str) -> bool {
    folder(dir).join(".git").exists()
}

/// The canonical form of `path`, as plain text; `None` when it does not exist.
fn canonical(path: &Path) -> Option<String> {
    std::fs::canonicalize(path).ok().map(|p| plain(&p))
}

fn text_at(args: &[Value], at: usize) -> Option<&str> {
    match args.get(at) {
        Some(Value::Str(text)) => Some(text),
        _ => None,
    }
}

impl State {
    /// What mod `who` may read: its own folder, and around each open pane (`fs::pane_scope`).
    fn fs_roots(&self, who: &str) -> Vec<Scope> {
        let mut roots = Vec::new();
        if let Some(dir) = self.mods.as_ref().map(|m| m.mods_dir.join(who)) {
            roots.extend(canonical(&dir).map(Scope::Tree));
        }
        let home = std::env::var("USERPROFILE")
            .ok()
            .and_then(|h| canonical(Path::new(&h)));
        let panes: Vec<u32> = self
            .tabs
            .tabs()
            .iter()
            .flat_map(|t| t.pane_ids())
            .map(|p| p.value())
            .collect();
        for pane in panes {
            let cwd = self.with_pane_grid(pane, |g| g.cwd.clone()).flatten();
            let Some(cwd) = cwd.and_then(|c| canonical(Path::new(&c))) else {
                continue;
            };
            roots.push(fs::pane_scope(&cwd, &has_git, home.as_deref()));
        }
        roots
    }

    /// `path` made absolute (from the focused pane's folder), canonical, and inside the scope.
    fn fs_target(&self, who: &str, path: &str) -> Result<String, String> {
        let mut full = PathBuf::from(path);
        if full.is_relative() {
            let cwd = self.session.term.grid.cwd.clone();
            let Some(cwd) = cwd else {
                return Err("relative path and no folder for the focused pane".into());
            };
            full = Path::new(&cwd).join(full);
        }
        let Some(found) = canonical(&full) else {
            return Err("no such file or folder".into());
        };
        if fs::allowed(&found, &self.fs_roots(who)) {
            Ok(found)
        } else {
            Err(OUTSIDE.into())
        }
    }

    /// `[path]`: the file's text (bytes that are not UTF-8 become U+FFFD), up to 256 KB.
    pub(super) fn api_fs_read(&self, who: &str, args: &[Value]) -> Answer {
        let Some(path) = text_at(args, 0) else {
            return Err("bad argument #1 to 'rusty.fs.read' (string expected)".into());
        };
        let found = self.fs_target(who, path)?;
        let meta = std::fs::metadata(&found).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("not a file".into());
        }
        if meta.len() > READ_MAX {
            return Err("file too large".into());
        }
        let bytes = std::fs::read(&found).map_err(|e| e.to_string())?;
        Ok(Value::Str(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// `[path]`: "file", "dir", or nil (missing or outside the scope).
    pub(super) fn api_fs_kind(&self, who: &str, args: &[Value]) -> Answer {
        let Some(path) = text_at(args, 0) else {
            return Err("bad argument #1 to 'rusty.fs.kind' (string expected)".into());
        };
        let Ok(found) = self.fs_target(who, path) else {
            return Ok(Value::Nil);
        };
        Ok(match std::fs::metadata(&found) {
            Ok(m) if m.is_dir() => Value::Str("dir".into()),
            Ok(m) if m.is_file() => Value::Str("file".into()),
            _ => Value::Nil,
        })
    }

    /// `[name, from|nil]`: the first `name` in `from` (the focused pane's folder by default)
    /// and its parents up to the project folder; nil when there is none.
    pub(super) fn api_fs_find_up(&self, who: &str, args: &[Value]) -> Answer {
        let Some(name) = text_at(args, 0) else {
            return Err("bad argument #1 to 'rusty.fs.find_up' (string expected)".into());
        };
        let plain_name =
            !name.is_empty() && name != "." && name != ".." && !name.contains(['\\', '/', ':']);
        if !plain_name {
            return Err(
                "bad argument #1 to 'rusty.fs.find_up' (a plain file name expected)".into(),
            );
        }
        let from = match text_at(args, 1) {
            Some(from) => from.to_string(),
            None => match self.session.term.grid.cwd.clone() {
                Some(cwd) => cwd,
                None => return Ok(Value::Nil),
            },
        };
        // A folder that is gone finds nothing; one outside the scope is an error.
        let start = match self.fs_target(who, &from) {
            Ok(start) => start,
            Err(why) if why == OUTSIDE => return Err(why),
            Err(_) => return Ok(Value::Nil),
        };
        let roots = self.fs_roots(who);
        for dir in fs::project_chain(&start, &has_git)
            .into_iter()
            .take(LEVELS_MAX)
        {
            let Some(hit) = canonical(&folder(dir).join(name)) else {
                continue;
            };
            if fs::allowed(&hit, &roots) {
                return Ok(Value::Str(hit));
            }
        }
        Ok(Value::Nil)
    }
}
