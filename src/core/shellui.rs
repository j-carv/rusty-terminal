//! Pure helpers behind the shell-integration UI of the window: which links may be opened,
//! how `path:line:col` is read, the command line of the editor, the ticks of finished commands
//! on the scrollbar, and the bookkeeping that tells when a finished command deserves an alert.
//! The window only moves pixels and calls the system; every decision is here and tested.

use crate::core::chrome::scroll_tick;
use crate::core::grid::{Grid, MarkKind};
use crate::core::layout::Rect;
use std::time::{Duration, Instant};

/// Longest link (bytes) that is considered at all.
const MAX_LINK: usize = 2048;
/// Schemes that may be opened; everything else is text.
const SCHEMES: &[&str] = &["http", "https", "file", "mailto"];
/// Files that a `file:` link must not open, because opening them runs code.
const RUNNABLE: &[&str] = &[
    "exe",
    "com",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "msi",
    "msp",
    "scr",
    "lnk",
    "pif",
    "cpl",
    "hta",
    "reg",
    "jar",
    "dll",
    "url",
    "appref-ms",
];

/// What a click on a link does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// Give the text to the shell's `open` verb (`http`, `https`, `mailto`).
    Open(String),
    /// A local file or folder, by its native path (from a `file:` link).
    OpenPath(String),
    /// A source position, for the configured editor.
    Edit(PathLoc),
}

/// The link a URI stands for, if it may be opened. `uri` is what a program wrote (OSC 8) or
/// what looks like a URL on screen; `www.` URLs get `https://`.
pub fn classify_uri(uri: &str) -> Option<Link> {
    let uri = uri.trim();
    if uri.len() > MAX_LINK
        || uri
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '"')
    {
        return None;
    }
    if uri.len() > 4 && uri[..4].eq_ignore_ascii_case("www.") {
        return classify_uri(&format!("https://{uri}"));
    }
    let (scheme, rest) = uri.split_once(':')?;
    let scheme = scheme.to_ascii_lowercase();
    if !SCHEMES.contains(&scheme.as_str()) {
        return None;
    }
    match scheme.as_str() {
        "http" | "https" => {
            let host = rest.strip_prefix("//")?;
            host.starts_with(|c: char| c.is_alphanumeric() || c == '[')
                .then(|| Link::Open(uri.to_string()))
        }
        "mailto" => (!rest.is_empty()).then(|| Link::Open(uri.to_string())),
        _ => {
            // `file:` links need a local path that is not a program.
            let url = crate::core::vt::parse_file_url(uri.as_bytes())?;
            (url.host.is_none() && !runnable(&url.path)).then_some(Link::OpenPath(url.path))
        }
    }
}

/// True when opening `path` would run it (see [`RUNNABLE`]).
pub fn runnable(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| RUNNABLE.iter().any(|r| ext.eq_ignore_ascii_case(r)))
}

// ----- path:line:col -----

/// A source position written as `path:line` or `path:line:col`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathLoc {
    pub path: String,
    pub line: u32,
    /// 1 when the text has no column.
    pub col: u32,
}

/// True for a character that can be part of a path token on screen.
pub fn is_path_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !"\"'<>|*?`".contains(c)
}

/// Splits `text:number`.
fn split_number(s: &str) -> Option<(&str, u32)> {
    let (rest, digits) = s.rsplit_once(':')?;
    if rest.is_empty() || digits.is_empty() || digits.len() > 7 {
        return None;
    }
    digits.parse().ok().map(|n| (rest, n))
}

/// Reads a token such as `src\core\grid.rs:1204:13` (or `./a.c:7`): a path that looks like one
/// (a separator, or an extension) followed by a line and optionally a column. A drive letter
/// is fine (`C:\x\y.rs:3`). Trailing punctuation is ignored.
pub fn parse_path_loc(token: &str) -> Option<PathLoc> {
    let s = token.trim_end_matches(['.', ',', ';', ':', ')', ']', '}']);
    let (rest, last) = split_number(s)?;
    let (path, line, col) = match split_number(rest) {
        Some((path, line)) => (path, line, last),
        None => (rest, last, 1),
    };
    let sep = path.contains(['\\', '/']);
    let ext = path.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && (1..=8).contains(&ext.len())
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
            && ext.chars().any(|c| c.is_ascii_alphabetic())
    });
    let ok = line > 0 && !path.contains("://") && !path.starts_with("//") && (sep || ext);
    ok.then(|| PathLoc {
        path: path.to_string(),
        line,
        col: col.max(1),
    })
}

/// The program and parameter string for `[shell_integration] editor`: the template is split at
/// spaces (double quotes group), `{path}`, `{line}` and `{col}` are filled in and each argument
/// is quoted when needed; without `{path}` the path is added at the end. `None` for an empty
/// template or a path that could be read as shell syntax.
pub fn editor_command(template: &str, loc: &PathLoc) -> Option<(String, String)> {
    if loc
        .path
        .chars()
        .any(|c| c.is_control() || "\"%^&|<>".contains(c))
    {
        return None;
    }
    let mut parts = split_command(template);
    if parts.is_empty() {
        return None;
    }
    if !template.contains("{path}") {
        parts.push("{path}".into());
    }
    let program = parts.remove(0);
    let args: Vec<String> = parts
        .iter()
        .map(|a| {
            let a = a
                .replace("{path}", &loc.path)
                .replace("{line}", &loc.line.to_string())
                .replace("{col}", &loc.col.to_string());
            if a.is_empty() || a.contains(' ') {
                format!("\"{a}\"")
            } else {
                a
            }
        })
        .collect();
    Some((program, args.join(" ")))
}

/// Splits at spaces; a double-quoted run is one word (the quotes are dropped).
fn split_command(text: &str) -> Vec<String> {
    let (mut out, mut cur) = (Vec::new(), String::new());
    let (mut quoted, mut any) = (false, false);
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            ' ' | '\t' if !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

// ----- scrollbar ticks -----

/// Ticks `(y, failed)` of the finished commands along the track: one at the prompt of every
/// command that ran (an `A` mark followed by `C` and `D`), muted when it succeeded and red when
/// the exit code was not 0. Several commands on one pixel row make one tick, red if any failed.
/// `marks` come from `Grid::marks_in` for all stored lines; `y_of` maps an absolute line.
pub fn command_ticks(
    marks: impl IntoIterator<Item = (u64, MarkKind, Option<i32>)>,
    mut y_of: impl FnMut(u64) -> u32,
) -> Vec<(u32, bool)> {
    let mut out: Vec<(u32, bool)> = Vec::new();
    let (mut prompt, mut ran) = (None, false);
    for (line, kind, exit) in marks {
        match kind {
            MarkKind::PromptStart => (prompt, ran) = (Some(line), false),
            MarkKind::OutputStart => ran = true,
            MarkKind::CommandEnd => {
                if let (Some(at), true) = (prompt.take(), ran) {
                    let (y, failed) = (y_of(at), exit.is_some_and(|c| c != 0));
                    match out.last_mut() {
                        Some(last) if last.0 == y => last.1 |= failed,
                        _ => out.push((y, failed)),
                    }
                }
                ran = false;
            }
            MarkKind::CommandStart => {}
        }
    }
    out
}

/// [`command_ticks`] for the marks of `grid` along `track`.
pub fn grid_ticks(grid: &Grid, track: Rect) -> Vec<(u32, bool)> {
    let first = grid.first_abs_line();
    let total = (grid.scrollback().len() + grid.rows()) as u64;
    let marks = grid.marks_in(first..grid.end_abs_line());
    command_ticks(marks, |line| {
        scroll_tick(track, total, line.saturating_sub(first))
    })
}

// ----- alerts -----

/// A command that ended: its exit code and how long it ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    pub exit: Option<i32>,
    pub took: Duration,
}

/// Something a shell or the program in a pane did, for the mods (`command_started` and the
/// others in docs/MODS.md section 8). Recorded only while [`ShellWatch::record`] is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// A command's output started (OSC 133 `C`).
    Started,
    /// A command ended (OSC 133 `D`). `took` is zero when no `C` came before it.
    Ended { exit: Option<i32>, took: Duration },
    /// A BEL arrived.
    Bell,
    /// The working directory changed (OSC 7 or 9;9). The new one is in the grid's `cwd`.
    Cwd,
}

/// Most events kept between two looks of the window; older ones go first.
const EVENTS_MAX: usize = 64;

/// What a session saw from its shell since the window last looked.
#[derive(Debug, Default)]
pub struct ShellWatch {
    /// Commands whose output started: `(seq, when)`.
    started: Vec<(u64, Instant)>,
    /// Commands that ended.
    pub finished: Vec<Finished>,
    /// Desktop notifications asked for (OSC 9, OSC 777).
    pub notices: usize,
    /// Events for the mods, in order. Filled only when `record` is set (no mod, no events).
    pub events: Vec<ShellEvent>,
    /// Whether [`ShellWatch::absorb`] keeps `events` at all.
    pub record: bool,
    /// The bell count seen by the last `absorb`.
    bells_seen: u32,
}

impl ShellWatch {
    fn push(&mut self, event: ShellEvent) {
        if self.events.len() >= EVENTS_MAX {
            self.events.remove(0);
        }
        self.events.push(event);
    }

    /// Empties the grid's event queues, stamping them with `now`.
    pub fn absorb(&mut self, grid: &mut Grid, now: Instant) {
        for s in grid.command_started.drain(..) {
            if self.started.len() >= 16 {
                self.started.remove(0);
            }
            self.started.push((s.seq, now));
            if self.record {
                self.push(ShellEvent::Started);
            }
        }
        for f in grid.command_finished.drain(..) {
            let at = f
                .seq
                .and_then(|seq| self.started.iter().position(|s| s.0 == seq));
            let began = at.map(|at| self.started.remove(at).1);
            if let Some(began) = began {
                self.finished.push(Finished {
                    exit: f.exit,
                    took: now.saturating_duration_since(began),
                });
            }
            if self.record {
                let took =
                    began.map_or(Duration::ZERO, |began| now.saturating_duration_since(began));
                self.push(ShellEvent::Ended { exit: f.exit, took });
            }
        }
        self.finished
            .drain(..self.finished.len().saturating_sub(16));
        self.notices += grid.notifications.drain(..).count();
        if self.record {
            if grid.bell_count != self.bells_seen {
                self.bells_seen = grid.bell_count;
                self.push(ShellEvent::Bell);
            }
            if std::mem::take(&mut grid.cwd_changed) {
                self.push(ShellEvent::Cwd);
            }
        }
    }

    /// What waits for the window, leaving the commands that are still running in place.
    pub fn take(&mut self) -> ShellWatch {
        ShellWatch {
            started: Vec::new(),
            finished: std::mem::take(&mut self.finished),
            notices: std::mem::take(&mut self.notices),
            events: std::mem::take(&mut self.events),
            record: self.record,
            bells_seen: self.bells_seen,
        }
    }

    /// True if anything waits for the window.
    pub fn pending(&self) -> bool {
        !self.finished.is_empty() || self.notices > 0
    }
}

/// What an alert asks the window to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Alert {
    /// Flash the taskbar button.
    pub flash: bool,
    /// Light the tab's dot (in the failure colour when `failed`).
    pub dot: bool,
    pub failed: bool,
}

/// The alert for what a pane saw. `watching` is a focused window showing the pane's tab: then
/// nothing needs saying. The flash is for a window that is not in front; the dot is for a tab
/// that is not.
pub fn alert_for(
    watch: &ShellWatch,
    notify_after_secs: u32,
    window_focused: bool,
    tab_active: bool,
) -> Alert {
    let mut alert = Alert::default();
    if window_focused && tab_active {
        return alert;
    }
    let limit = Duration::from_secs(u64::from(notify_after_secs));
    let long = |f: &Finished| notify_after_secs > 0 && f.took >= limit;
    let failed = |f: &Finished| long(f) && f.exit.is_some_and(|c| c != 0);
    let any = watch.finished.iter().any(long) || watch.notices > 0;
    alert.failed = watch.finished.iter().any(failed);
    alert.flash = any && !window_focused;
    alert.dot = any && !tab_active;
    alert
}

#[cfg(test)]
mod tests;
