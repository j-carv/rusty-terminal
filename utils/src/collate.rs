//! String ordering for names (`ls`, globbing, `sort` without `-n`).
//!
//! `LC_ALL`, `LC_COLLATE` or `LANG` set to `C`/`POSIX` gives plain byte order. When none is set,
//! Unix keeps byte order (a process without a locale is in the C locale) while Windows uses a
//! case-insensitive order like Explorer's, with the byte order as tie breaker.

use std::cmp::Ordering;

fn locale() -> Option<String> {
    for key in ["LC_ALL", "LC_COLLATE", "LANG"] {
        if let Ok(v) = std::env::var(key) {
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// True when names must compare as raw bytes.
pub fn is_bytewise() -> bool {
    match locale() {
        Some(l) => l == "C" || l == "POSIX" || l.starts_with("C."),
        None => cfg!(unix),
    }
}

/// Compares ignoring case first, then by bytes (so `a` sorts before `A`: same as `en_US` order for ASCII).
pub fn folded(a: &str, b: &str) -> Ordering {
    let ka = a.chars().flat_map(char::to_lowercase);
    let kb = b.chars().flat_map(char::to_lowercase);
    ka.cmp(kb).then_with(|| b.cmp(a))
}

/// The ordering `ls` and the glob expander use.
pub fn cmp(a: &str, b: &str) -> Ordering {
    if is_bytewise() {
        a.cmp(b)
    } else {
        folded(a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_order() {
        let mut v = vec!["b", "A", "a", "B", "_x", "c"];
        v.sort_by(|x, y| folded(x, y));
        assert_eq!(v, ["_x", "a", "A", "b", "B", "c"]);
    }
}
