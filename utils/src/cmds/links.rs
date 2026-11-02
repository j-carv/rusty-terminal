//! `ln`: hard links, and symbolic links with `-s` (on Windows a clear error when the
//! "create symbolic links" privilege is missing; Developer Mode or an administrator has it).

use crate::ctx::Ctx;
use crate::fsx;
use crate::opts::{self, flag, val, Opt};
use std::fs;
use std::io;
use std::path::Path;

const SPEC: &[Opt] = &[
    flag('s', "symbolic"),
    flag('f', "force"),
    flag('n', "no-dereference"),
    flag('v', "verbose"),
    flag('T', "no-target-directory"),
    flag('r', "relative"),
    val('t', "target-directory"),
    flag('i', "interactive"),
    flag('L', "logical"),
    flag('P', "physical"),
];

/// Windows error 1314: the process lacks `SeCreateSymbolicLinkPrivilege`.
fn privilege_text(e: &io::Error) -> String {
    if e.raw_os_error() == Some(1314) {
        "A required privilege is not held by the client (enable Developer Mode or run as administrator)".to_string()
    } else {
        fsx::err_text(e)
    }
}

fn make_symlink(target: &str, link: &str) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        // The kind must be known up front: relative targets are resolved from the link's folder.
        let base = Path::new(link)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let resolved = base.join(target);
        let is_dir = fs::metadata(&resolved)
            .or_else(|_| fs::metadata(target))
            .is_ok_and(|m| m.is_dir());
        if is_dir {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        }
    }
}

/// `target` relative to the directory that will hold `link` (for `-r`).
fn relative_target(target: &str, link: &str) -> Option<String> {
    let abs_target = fs::canonicalize(target).ok()?;
    let link_dir = Path::new(link)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let abs_dir = fs::canonicalize(link_dir).ok()?;
    let (t, d): (Vec<_>, Vec<_>) = (
        abs_target.components().collect(),
        abs_dir.components().collect(),
    );
    let common = t.iter().zip(&d).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".into(); d.len() - common];
    parts.extend(
        t[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    Some(if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    })
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    let mut ops = p.operand_strings();
    let dir_opt = p.value('t').map(String::from);
    if ops.is_empty() {
        return c.usage("missing file operand", 1);
    }
    let (symbolic, force, verbose) = (p.has('s'), p.has('f'), p.has('v'));
    let no_target_dir = p.has('T');
    // Decide the destination directory, if any.
    let dest_dir: Option<String> = if let Some(d) = dir_opt {
        Some(d)
    } else if ops.len() >= 2 && !no_target_dir {
        let last = ops.last().cloned().unwrap_or_default();
        let is_dir = if p.has('n') {
            fs::symlink_metadata(&last).is_ok_and(|m| m.is_dir())
        } else {
            fs::metadata(&last).is_ok_and(|m| m.is_dir())
        };
        is_dir.then_some(last)
    } else {
        None
    };
    let sources: Vec<String>;
    let mut jobs: Vec<(String, String)> = Vec::new();
    match &dest_dir {
        Some(d) => {
            sources = if p.value('t').is_some() {
                ops
            } else {
                ops[..ops.len() - 1].to_vec()
            };
            for s in &sources {
                jobs.push((s.clone(), fsx::join_path(d, fsx::base_name(s))));
            }
        }
        None => {
            if ops.len() == 1 {
                // `ln TARGET` links into the current directory.
                let s = ops.remove(0);
                jobs.push((s.clone(), format!("./{}", fsx::base_name(&s))));
            } else if ops.len() == 2 {
                jobs.push((ops[0].clone(), ops[1].clone()));
            } else {
                let last = ops.last().cloned().unwrap_or_default();
                return match fs::metadata(&last) {
                    Ok(_) => c.usage(format_args!("target '{last}': Not a directory"), 1),
                    Err(e) => c.usage(format_args!("target '{last}': {}", fsx::err_text(&e)), 1),
                };
            }
        }
    }
    let mut status = 0;
    for (target, link) in jobs {
        if let Err(msg) = link_one(&target, &link, symbolic, force, verbose, p.has('r'), c) {
            c.error(msg);
            status = 1;
        }
    }
    status
}

fn link_one(
    target: &str,
    link: &str,
    symbolic: bool,
    force: bool,
    verbose: bool,
    relative: bool,
    c: &mut Ctx,
) -> Result<(), String> {
    let kind = if symbolic { "symbolic" } else { "hard" };
    if fs::symlink_metadata(link).is_ok() {
        if !force {
            return Err(format!(
                "failed to create {kind} link '{link}': File exists"
            ));
        }
        let removed = fs::remove_file(link).or_else(|_| fs::remove_dir(link));
        if let Err(e) = removed {
            return Err(format!("cannot remove '{link}': {}", fsx::err_text(&e)));
        }
    }
    if !symbolic && fs::metadata(target).is_ok_and(|m| m.is_dir()) {
        return Err(format!("{target}: hard link not allowed for directory"));
    }
    let res = if symbolic {
        let t = if relative {
            relative_target(target, link).unwrap_or_else(|| target.to_string())
        } else {
            target.to_string()
        };
        make_symlink(&t, link)
    } else {
        fs::hard_link(target, link)
    };
    match res {
        Ok(()) => {
            if verbose {
                let arrow = if symbolic { "->" } else { "=>" };
                c.out.s(&format!("'{link}' {arrow} '{target}'\n"));
            }
            Ok(())
        }
        Err(e) => {
            let msg = privilege_text(&e);
            if !symbolic && e.kind() == io::ErrorKind::NotFound {
                return Err(format!(
                    "failed to access '{target}': {}",
                    fsx::err_text(&e)
                ));
            }
            Err(format!("failed to create {kind} link '{link}': {msg}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privilege_message() {
        let e = io::Error::from_raw_os_error(1314);
        if cfg!(windows) {
            assert!(privilege_text(&e).contains("Developer Mode"));
        }
        let nf = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(privilege_text(&nf), "No such file or directory");
    }
}
