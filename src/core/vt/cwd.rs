//! Working directory and notification OSC sequences: OSC 7 and OSC 9;9 (working directory),
//! OSC 9 and OSC 777 (desktop notifications).
//!
//! The parsing helpers are pure functions of bytes; the `impl Grid` part stores the result
//! (`cwd`, `notifications`). Everything tolerates garbage: a sequence that does not parse is
//! ignored.

use crate::core::grid::{Grid, Notification};

/// Longest working directory kept, in characters.
const MAX_PATH_CHARS: usize = 4096;
const MAX_NOTIFICATION_TITLE: usize = 256;
const MAX_NOTIFICATION_BODY: usize = 1024;
const MAX_PENDING_NOTIFICATIONS: usize = 8;
/// ConEmu OSC 9 sub-commands are `9;1` to `9;12`; anything else after `9;` is text.
const MAX_CONEMU_CODE: u32 = 12;

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.join(&b';')
}
// ----- OSC 7 -----

/// A parsed `file://host/path` URL.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct FileUrl {
    /// `None` for an empty host or `localhost`.
    pub host: Option<String>,
    /// The path in the form the OS uses (drive-letter paths get back slashes).
    pub path: String,
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Decodes `%XX` escapes (UTF-8 bytes); a `%` not followed by two hex digits stays as is.
pub(crate) fn percent_decode(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let pair = raw
            .get(i + 1)
            .copied()
            .and_then(hex)
            .zip(raw.get(i + 2).copied().and_then(hex));
        match (raw[i], pair) {
            (b'%', Some((hi, lo))) => {
                out.push(hi << 4 | lo);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

fn strip_prefix_ci<'a>(raw: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    let head = raw.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &raw[prefix.len()..])
}

/// A path that can be used: not empty, no control characters, not absurdly long.
fn clean_path(text: String) -> Option<String> {
    let ok = !text.is_empty()
        && text.chars().count() <= MAX_PATH_CHARS
        && !text.chars().any(char::is_control);
    ok.then_some(text)
}

/// `/C:/Users/x` is the drive-letter path `C:\Users\x`; other paths are kept.
pub(crate) fn native_path(path: &str) -> String {
    let b = path.as_bytes();
    let drive = b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':';
    if !drive || (b.len() > 3 && b[3] != b'/') {
        return path.to_string();
    }
    let rest = &path[3..];
    let tail = if rest.is_empty() {
        "\\".to_string()
    } else {
        rest.replace('/', "\\")
    };
    format!("{}{tail}", &path[1..3])
}

/// Parses `file://host/path` (percent-encoded UTF-8; query and fragment are ignored).
/// `file://C:/dir` (a drive letter where the host goes) is read as a local drive path.
pub(crate) fn parse_file_url(raw: &[u8]) -> Option<FileUrl> {
    let rest = strip_prefix_ci(raw, b"file://")?;
    let end = rest.iter().position(|&b| b == b'?' || b == b'#');
    let rest = &rest[..end.unwrap_or(rest.len())];
    let slash = rest.iter().position(|&b| b == b'/')?;
    let (host_raw, path_raw) = rest.split_at(slash);
    let drive_as_host = matches!(host_raw, [d, b':'] if d.is_ascii_alphabetic());
    let (host, path_raw) = if drive_as_host {
        (String::new(), [b"/", host_raw, path_raw].concat())
    } else {
        let host = String::from_utf8_lossy(&percent_decode(host_raw)).into_owned();
        (host, path_raw.to_vec())
    };
    let path = String::from_utf8_lossy(&percent_decode(&path_raw)).into_owned();
    let path = clean_path(native_path(&path))?;
    let local = host.is_empty() || host.eq_ignore_ascii_case("localhost");
    Some(FileUrl {
        host: (!local).then_some(host),
        path,
    })
}

// ----- OSC 9;9 -----

/// The path of `9;9;"path"` given the parts after `9;9` (a path may contain `;`). Quotes are
/// optional.
pub(crate) fn parse_conemu_path(parts: &[&[u8]]) -> Option<String> {
    let joined = join(parts);
    let text = String::from_utf8_lossy(&joined);
    let text = text.trim();
    let text = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    clean_path(text.to_string())
}

/// The ConEmu sub-command of `OSC 9 ; <code> ; ...`, when the first field is one of them
/// (a number from 1 to 12). Free text, including text that merely contains digits, is not.
pub(crate) fn conemu_code(first: &[u8]) -> Option<u32> {
    if first.is_empty() || first.len() > 2 || !first.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let code = std::str::from_utf8(first).ok()?.parse().ok()?;
    (1..=MAX_CONEMU_CODE).contains(&code).then_some(code)
}

fn clean_text(raw: &[u8], max: usize) -> String {
    String::from_utf8_lossy(raw)
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

impl Grid {
    /// OSC 7 ; file://host/path
    pub(crate) fn osc_cwd_url(&mut self, parts: &[&[u8]]) {
        let Some(url) = parse_file_url(&join(parts)) else {
            return;
        };
        if self.is_foreign_host(url.host.as_deref()) {
            return;
        }
        self.set_cwd(url.path, url.host);
    }

    /// OSC 9: `9;9;path` is the working directory, other `9;<1-12>;...` are ConEmu commands
    /// (ignored), anything else is the text of a notification.
    pub(crate) fn osc_9(&mut self, parts: &[&[u8]]) {
        let Some(first) = parts.first() else {
            return;
        };
        match conemu_code(first) {
            Some(9) => {
                if let Some(path) = parse_conemu_path(&parts[1..]) {
                    self.set_cwd(path, None);
                }
            }
            Some(_) => {}
            None => self.queue_notification(&[], &join(parts)),
        }
    }

    /// OSC 777 ; notify ; title ; body
    pub(crate) fn osc_777(&mut self, parts: &[&[u8]]) {
        if let [b"notify", title, body @ ..] = parts {
            self.queue_notification(title, &join(body));
        }
    }

    fn queue_notification(&mut self, title: &[u8], body: &[u8]) {
        let title = clean_text(title, MAX_NOTIFICATION_TITLE);
        let body = clean_text(body, MAX_NOTIFICATION_BODY);
        if title.is_empty() && body.is_empty() {
            return;
        }
        if self.notifications.len() >= MAX_PENDING_NOTIFICATIONS {
            self.notifications.remove(0);
        }
        self.notifications.push(Notification { title, body });
    }

    fn set_cwd(&mut self, path: String, host: Option<String>) {
        if self.cwd.as_deref() != Some(path.as_str()) || self.cwd_host != host {
            self.cwd_changed = true;
        }
        self.cwd = Some(path);
        self.cwd_host = host;
    }

    /// Tells the grid the name of this computer. Once set, OSC 7 URLs naming another host
    /// (a shell in an SSH session) are ignored, so `cwd` is always a local path.
    pub fn set_local_host(&mut self, name: &str) {
        self.local_host = name.to_string();
    }

    fn is_foreign_host(&self, host: Option<&str>) -> bool {
        match host {
            Some(h) => !self.local_host.is_empty() && !h.eq_ignore_ascii_case(&self.local_host),
            None => false,
        }
    }

    /// `cwd` when it belongs to this computer: no host, `localhost`, or `local_host`.
    pub fn cwd_for_host(&self, local_host: &str) -> Option<&str> {
        let ours = match &self.cwd_host {
            Some(h) => h.eq_ignore_ascii_case(local_host),
            None => true,
        };
        self.cwd.as_deref().filter(|_| ours)
    }
}

#[cfg(test)]
mod tests;
