//! Turns [`Facts`] into drawable segments, one function per segment, using the theme only for
//! colours, glyphs and thresholds.

use crate::ansi::Rgb;
use crate::facts::Facts;
use crate::git::{hex, GitStatus, HeadInfo};
use crate::path::{self, PathStyle};
use crate::theme::Theme;

/// A run of text, optionally in its own colour (otherwise the segment's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// Text.
    pub text: String,
    /// Colour override.
    pub fg: Option<Rgb>,
    /// Bold override.
    pub bold: Option<bool>,
}

impl Span {
    fn plain(text: impl Into<String>) -> Span {
        Span {
            text: text.into(),
            fg: None,
            bold: None,
        }
    }

    fn colored(text: impl Into<String>, fg: Option<Rgb>) -> Span {
        Span {
            text: text.into(),
            fg,
            bold: None,
        }
    }
}

/// A drawable piece of the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Segment name (`path`, `git`, ...).
    pub name: &'static str,
    /// Content.
    pub spans: Vec<Span>,
    /// Default text colour.
    pub fg: Option<Rgb>,
    /// Background (`None`: drawn as plain text without a block).
    pub bg: Option<Rgb>,
    /// Bold text.
    pub bold: bool,
}

impl Segment {
    /// Concatenated text (for tests and width checks).
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

/// Fallback colours (Rusty Dark) for keys a theme leaves out.
pub mod palette {
    use crate::ansi::Rgb;
    pub const TEXT: Rgb = Rgb(0xD7, 0xDA, 0xE0);
    pub const MUTED: Rgb = Rgb(0x8B, 0x93, 0xA1);
    pub const GREEN: Rgb = Rgb(0x7B, 0xC9, 0x6F);
    pub const AMBER: Rgb = Rgb(0xE9, 0xB4, 0x4C);
    pub const RED: Rgb = Rgb(0xE5, 0x53, 0x4B);
    pub const BLUE: Rgb = Rgb(0x6C, 0xB6, 0xFF);
}

/// Spans plus, optionally, the `(fg, bg)` theme keys of the state the segment is in.
type Built = (Vec<Span>, Option<(&'static str, &'static str)>);

/// Builds segment `name`, or `None` when it has nothing to show (or is disabled by the theme).
pub fn build(name: &str, f: &Facts, t: &Theme) -> Option<Segment> {
    if !t.bool(name, "enabled", true) {
        return None;
    }
    let (spans, state_style) = match name {
        "path" => (path_spans(f, t), None),
        "git" => git_spans(f.git.as_ref()?, t),
        "status" => status_spans(f, t)?,
        "duration" => (duration_spans(f, t)?, None),
        "time" => (time_spans(f, t)?, None),
        "user" => (user_spans(f, t)?, None),
        "admin" => (admin_spans(f, t)?, None),
        "venv" => (venv_spans(f, t)?, None),
        "node" => (marker_spans(f.node.as_ref()?, "node", t), None),
        "rust" => (marker_spans(f.rust.as_ref()?, "rust", t), None),
        "jobs" => (jobs_spans(f, t)?, None),
        _ => return None,
    };
    let (fg_key, bg_key) = state_style.unwrap_or(("fg", "bg"));
    let name: &'static str = crate::theme::SEGMENTS.iter().find(|n| **n == name)?;
    Some(Segment {
        name,
        spans: with_icon(spans, name, t),
        fg: t
            .color(name, fg_key)
            .or_else(|| t.color(name, "fg"))
            .or(Some(palette::TEXT)),
        bg: if t.get(name, bg_key).is_some() {
            t.color(name, bg_key)
        } else {
            t.color(name, "bg")
        },
        bold: t.bool(name, "bold", false),
    })
}

fn with_icon(mut spans: Vec<Span>, name: &str, t: &Theme) -> Vec<Span> {
    let icon = t.string(name, "icon", "");
    if !icon.is_empty() {
        spans.insert(0, Span::plain(format!("{icon} ")));
    }
    spans
}

fn path_spans(f: &Facts, t: &Theme) -> Vec<Span> {
    let style = t
        .get("path", "style")
        .and_then(PathStyle::parse)
        .unwrap_or(PathStyle::Short);
    let max = t.uint("path", "max_length", 30) as usize;
    let sep = t.string("path", "separator", "/");
    let view = path::parse(&f.cwd, f.home.as_deref());
    vec![Span::plain(path::render(&view, style, max, &sep))]
}

/// Human duration: `850ms`, `2.5s`, `14s`, `2m 05s`, `1h 02m`, `1d 3h`.
pub fn format_duration(ms: u64) -> String {
    let secs = ms / 1000;
    match ms {
        0..=999 => format!("{ms}ms"),
        1000..=9_999 => format!("{}.{}s", secs, (ms % 1000) / 100),
        10_000..=59_999 => format!("{secs}s"),
        60_000..=3_599_999 => format!("{}m {:02}s", secs / 60, secs % 60),
        3_600_000..=86_399_999 => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
        _ => format!("{}d {}h", secs / 86_400, secs % 86_400 / 3600),
    }
}

fn duration_spans(f: &Facts, t: &Theme) -> Option<Vec<Span>> {
    let ms = f.duration_ms?;
    (ms >= t.uint("duration", "threshold_ms", 2000)).then(|| vec![Span::plain(format_duration(ms))])
}

fn status_spans(f: &Facts, t: &Theme) -> Option<Built> {
    if f.status == 0 {
        if !t.bool("status", "show_ok", false) {
            return None;
        }
        return Some((
            vec![Span::plain(t.string("status", "ok_icon", "\u{2713}"))],
            Some(("fg_ok", "bg_ok")),
        ));
    }
    let icon = t.string("status", "fail_icon", "\u{2717}");
    let code = if (0..=65_535).contains(&f.status) {
        f.status.to_string()
    } else {
        format!("0x{:08X}", f.status as u32)
    };
    let text = if t.bool("status", "show_code", true) {
        format!("{icon} {code}")
    } else {
        icon
    };
    Some((vec![Span::plain(text)], None))
}

fn time_spans(f: &Facts, t: &Theme) -> Option<Vec<Span>> {
    let tm = f.time?;
    let text = if t.bool("time", "seconds", false) {
        format!("{:02}:{:02}:{:02}", tm.hour, tm.minute, tm.second)
    } else {
        format!("{:02}:{:02}", tm.hour, tm.minute)
    };
    Some(vec![Span::plain(text)])
}

fn user_spans(f: &Facts, t: &Theme) -> Option<Vec<Span>> {
    if !(f.ssh || t.bool("user", "always", false)) {
        return None;
    }
    let user = f.user.as_deref().unwrap_or("?");
    let host = f.host.as_deref().unwrap_or("?");
    Some(vec![Span::plain(format!("{user}@{host}"))])
}

fn admin_spans(f: &Facts, t: &Theme) -> Option<Vec<Span>> {
    f.admin
        .then(|| vec![Span::plain(t.string("admin", "text", "admin"))])
}

fn venv_spans(f: &Facts, t: &Theme) -> Option<Vec<Span>> {
    let name = f.venv.as_deref()?;
    let max = t.uint("venv", "max_length", 24) as usize;
    let shown: String = if name.chars().count() > max {
        name.chars()
            .take(max.saturating_sub(1))
            .chain(['\u{2026}'])
            .collect()
    } else {
        name.to_string()
    };
    Some(vec![Span::plain(shown)])
}

fn marker_spans(m: &crate::facts::Marker, label: &str, t: &Theme) -> Vec<Span> {
    let label = t.string(label, "label", label);
    let text = match &m.hint {
        Some(h) if !label.is_empty() => format!("{label} {h}"),
        Some(h) => h.clone(),
        None => label,
    };
    vec![Span::plain(text)]
}

fn jobs_spans(f: &Facts, t: &Theme) -> Option<Vec<Span>> {
    (f.jobs > 0)
        .then(|| vec![Span::plain(f.jobs.to_string())])
        .map(|mut v| {
            let icon = t.string("jobs", "symbol", "\u{2726}");
            v.insert(0, Span::plain(format!("{icon} ")));
            v
        })
}

/// Label of an in-progress operation, with its step when known.
pub fn state_label(s: &crate::git::State) -> String {
    let base = match s.kind {
        "merge" => "merging",
        "rebase" => "rebasing",
        "cherry-pick" => "cherry-picking",
        "revert" => "reverting",
        "bisect" => "bisecting",
        other => other,
    };
    match s.step {
        Some((n, total)) => format!("{base} {n}/{total}"),
        None => base.to_string(),
    }
}

/// The quiet git segment (`detail = false`): the branch, a single dirty marker glued to it and an arrow
/// when ahead of / behind the upstream (no counters, no stash, no clean tick).
fn git_compact(g: &GitStatus, t: &Theme) -> Built {
    let glyph = |key: &str, default: &str| t.string("git", key, default);
    let color = |key: &str, fallback: Rgb| t.color_or("git", key, fallback);
    let branch = match &g.head {
        HeadInfo::Branch(b) | HeadInfo::Unborn(b) => b.clone(),
        HeadInfo::Detached(oid) => format!("{}{}", glyph("detached", "@"), &hex(oid)[..7]),
    };
    let mut spans = vec![Span::plain(branch)];
    let c = &g.counts;
    let conflicted = c.conflicted.is_some_and(|n| n > 0);
    if c.dirty() {
        let (key, fallback) = if conflicted {
            ("fg_conflicted", palette::RED)
        } else {
            ("fg_dirty", palette::AMBER)
        };
        spans.push(Span::colored(glyph("dirty", "*"), color(key, fallback)));
    }
    let mut arrows = String::new();
    let mut arrow_color = None;
    if let Some((ahead, behind)) = g.ahead_behind {
        if ahead > 0 {
            arrows.push_str(&glyph("ahead", "\u{21e1}"));
            arrow_color = color("fg_ahead", palette::GREEN);
        }
        if behind > 0 {
            arrows.push_str(&glyph("behind", "\u{21e3}"));
            arrow_color = color("fg_behind", palette::AMBER);
        }
    } else if g.ahead_behind_capped {
        arrows.push_str(&glyph("diverged", "\u{21c5}"));
        arrow_color = color("fg_behind", palette::AMBER);
    }
    if !arrows.is_empty() {
        spans.push(Span::colored(format!(" {arrows}"), arrow_color));
    }
    if let Some(state) = &g.state {
        spans.push(Span {
            text: format!(" {}", state_label(state)),
            fg: color("fg_state", palette::AMBER),
            bold: Some(true),
        });
    }
    if [c.staged, c.modified, c.deleted, c.untracked, c.conflicted].contains(&None) {
        spans.push(Span::colored(
            format!(" {}", glyph("unknown", "\u{2026}")),
            color("fg_unknown", palette::MUTED),
        ));
    }
    let style = if conflicted || g.state.is_some() {
        ("fg", "bg_alert")
    } else if c.dirty() {
        ("fg", "bg_dirty")
    } else {
        ("fg", "bg")
    };
    (spans, Some(style))
}

fn git_spans(g: &GitStatus, t: &Theme) -> Built {
    if !t.bool("git", "detail", true) {
        return git_compact(g, t);
    }
    let glyph = |key: &str, default: &str| t.string("git", key, default);
    let color = |key: &str, fallback: Rgb| t.color_or("git", key, fallback);
    let mut spans = Vec::new();
    let branch = match &g.head {
        HeadInfo::Branch(b) | HeadInfo::Unborn(b) => b.clone(),
        HeadInfo::Detached(oid) => format!("{}{}", glyph("detached", "@"), &hex(oid)[..7]),
    };
    spans.push(Span::plain(branch));
    if let Some((ahead, behind)) = g.ahead_behind {
        if ahead > 0 {
            spans.push(Span::colored(
                format!(" {}{ahead}", glyph("ahead", "\u{21e1}")),
                color("fg_ahead", palette::GREEN),
            ));
        }
        if behind > 0 {
            spans.push(Span::colored(
                format!(" {}{behind}", glyph("behind", "\u{21e3}")),
                color("fg_behind", palette::AMBER),
            ));
        }
    } else if g.ahead_behind_capped {
        spans.push(Span::colored(
            format!(" {}", glyph("diverged", "\u{21c5}")),
            color("fg_behind", palette::AMBER),
        ));
    }
    if let Some(state) = &g.state {
        spans.push(Span {
            text: format!(" {}", state_label(state)),
            fg: color("fg_state", palette::AMBER),
            bold: Some(true),
        });
    }
    let c = &g.counts;
    let mut conflicted = false;
    if [c.staged, c.modified, c.deleted, c.untracked, c.conflicted].contains(&None) {
        spans.push(Span::colored(
            format!(" {}", glyph("unknown", "\u{2026}")),
            color("fg_unknown", palette::MUTED),
        ));
    }
    for (count, key, default, fg_key, fg) in [
        (c.staged, "staged", "+", "fg_staged", palette::GREEN),
        (c.modified, "modified", "~", "fg_modified", palette::AMBER),
        (c.deleted, "deleted", "-", "fg_deleted", palette::RED),
        (c.untracked, "untracked", "?", "fg_untracked", palette::BLUE),
        (
            c.conflicted,
            "conflicted",
            "!",
            "fg_conflicted",
            palette::RED,
        ),
    ] {
        if let Some(n) = count.filter(|&n| n > 0) {
            conflicted |= key == "conflicted";
            spans.push(Span::colored(
                format!(" {}{n}", glyph(key, default)),
                color(fg_key, fg),
            ));
        }
    }
    let clean = !c.dirty()
        && g.state.is_none()
        && ![c.staged, c.modified, c.deleted, c.untracked].contains(&None);
    if clean && t.bool("git", "show_clean", true) {
        spans.push(Span::colored(
            format!(" {}", glyph("clean", "\u{2713}")),
            color("fg_clean", palette::GREEN),
        ));
    }
    if g.stash > 0 {
        spans.push(Span::colored(
            format!(" {}{}", glyph("stash", "\u{2261}"), g.stash),
            color("fg_stash", palette::MUTED),
        ));
    }
    let style = if conflicted || g.state.is_some() {
        ("fg", "bg_alert")
    } else if c.dirty() {
        ("fg", "bg_dirty")
    } else {
        ("fg", "bg")
    };
    (spans, Some(style))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{Counts, State};
    use crate::sys::TimeOfDay;

    fn theme(extra: &str) -> Theme {
        Theme::parse("t", extra, None).unwrap()
    }

    fn git(counts: Counts) -> GitStatus {
        GitStatus {
            head: HeadInfo::Branch("main".into()),
            oid: Some([1; 20]),
            upstream: Some("origin/main".into()),
            upstream_gone: false,
            ahead_behind: Some((0, 0)),
            ahead_behind_capped: false,
            state: None,
            stash: 0,
            counts,
        }
    }

    fn zero() -> Counts {
        Counts {
            staged: Some(0),
            modified: Some(0),
            deleted: Some(0),
            untracked: Some(0),
            conflicted: Some(0),
        }
    }

    fn facts_with(g: GitStatus) -> Facts {
        Facts {
            cwd: "/x".into(),
            git: Some(g),
            ..Facts::default()
        }
    }

    #[test]
    fn durations_are_human() {
        assert_eq!(format_duration(850), "850ms");
        assert_eq!(format_duration(2500), "2.5s");
        assert_eq!(format_duration(14_200), "14s");
        assert_eq!(format_duration(125_000), "2m 05s");
        assert_eq!(format_duration(3_723_000), "1h 02m");
        assert_eq!(format_duration(90_000_000), "1d 1h");
    }

    #[test]
    fn duration_hidden_below_threshold() {
        let t = theme("[duration]\n");
        let mut f = Facts {
            duration_ms: Some(1999),
            ..Facts::default()
        };
        assert!(build("duration", &f, &t).is_none());
        f.duration_ms = Some(2000);
        assert_eq!(build("duration", &f, &t).unwrap().text(), "2.0s");
        let t = theme("[duration]\nthreshold_ms = 100\n");
        f.duration_ms = Some(150);
        assert_eq!(build("duration", &f, &t).unwrap().text(), "150ms");
    }

    #[test]
    fn status_shows_failures_and_optionally_success() {
        let t = theme("[status]\n");
        let mut f = Facts::default();
        assert!(build("status", &f, &t).is_none());
        f.status = 127;
        assert_eq!(build("status", &f, &t).unwrap().text(), "\u{2717} 127");
        f.status = -1_073_741_510;
        assert_eq!(
            build("status", &f, &t).unwrap().text(),
            "\u{2717} 0xC000013A"
        );
        let t = theme("[status]\nshow_ok = true\nbg = #ff0000\nbg_ok = #00ff00\n");
        f.status = 0;
        let s = build("status", &f, &t).unwrap();
        assert_eq!(
            (s.text().as_str(), s.bg),
            ("\u{2713}", Some(Rgb(0, 255, 0)))
        );
        f.status = 1;
        assert_eq!(build("status", &f, &t).unwrap().bg, Some(Rgb(255, 0, 0)));
    }

    #[test]
    fn clean_repo_shows_a_check() {
        let t = theme("[git]\n");
        let s = build("git", &facts_with(git(zero())), &t).unwrap();
        assert_eq!(s.text(), "main \u{2713}");
    }

    #[test]
    fn dirty_repo_lists_counts_in_a_fixed_order() {
        let t = theme("[git]\nbg = #111111\nbg_dirty = #222222\n");
        let mut g = git(Counts {
            staged: Some(3),
            modified: Some(2),
            deleted: Some(1),
            untracked: Some(4),
            conflicted: Some(0),
        });
        g.ahead_behind = Some((2, 1));
        g.stash = 2;
        let s = build("git", &facts_with(g), &t).unwrap();
        assert_eq!(s.text(), "main \u{21e1}2 \u{21e3}1 +3 ~2 -1 ?4 \u{2261}2");
        assert_eq!(s.bg, Some(Rgb(0x22, 0x22, 0x22)));
    }

    #[test]
    fn compact_git_shows_branch_one_marker_and_bare_arrows() {
        let t = theme("[git]\ndetail = false\n");
        let clean = build("git", &facts_with(git(zero())), &t).unwrap();
        assert_eq!(clean.text(), "main", "no tick and no counters when clean");
        let mut g = git(Counts {
            staged: Some(3),
            modified: Some(2),
            deleted: Some(1),
            untracked: Some(4),
            conflicted: Some(0),
        });
        g.ahead_behind = Some((2, 1));
        g.stash = 2;
        let s = build("git", &facts_with(g), &t).unwrap();
        assert_eq!(
            s.text(),
            "main* \u{21e1}\u{21e3}",
            "one marker, arrows without numbers"
        );
        let mut behind = git(zero());
        behind.ahead_behind = Some((0, 4));
        let s = build("git", &facts_with(behind), &t).unwrap();
        assert_eq!(s.text(), "main \u{21e3}");
    }

    #[test]
    fn compact_git_keeps_operations_conflicts_and_unknowns_visible() {
        let t = theme("[git]\ndetail = false\nfg_conflicted = #ff0000\nfg_dirty = #00ff00\nbg_alert = #330000\n");
        let mut g = git(Counts {
            conflicted: Some(2),
            ..zero()
        });
        g.state = Some(State {
            kind: "merge",
            step: None,
        });
        let s = build("git", &facts_with(g), &t).unwrap();
        assert_eq!(s.text(), "main* merging");
        assert_eq!(
            s.spans[1].fg,
            Some(Rgb(255, 0, 0)),
            "conflicts tint the marker"
        );
        assert_eq!(s.bg, Some(Rgb(0x33, 0, 0)));
        let modified = git(Counts {
            modified: Some(1),
            ..zero()
        });
        let s = build("git", &facts_with(modified), &t).unwrap();
        assert_eq!(s.spans[1].fg, Some(Rgb(0, 255, 0)));
        let unknown = git(Counts {
            staged: None,
            ..zero()
        });
        assert_eq!(
            build("git", &facts_with(unknown), &t).unwrap().text(),
            "main \u{2026}"
        );
    }

    #[test]
    fn unknown_counts_show_an_ellipsis_instead_of_a_check() {
        let t = theme("[git]\n");
        let g = git(Counts {
            staged: Some(0),
            modified: None,
            deleted: None,
            untracked: None,
            conflicted: Some(0),
        });
        assert_eq!(
            build("git", &facts_with(g), &t).unwrap().text(),
            "main \u{2026}"
        );
    }

    #[test]
    fn state_and_conflicts_use_the_alert_background() {
        let t = theme("[git]\nbg = #111111\nbg_alert = #330000\n");
        let mut g = git(Counts {
            conflicted: Some(2),
            ..zero()
        });
        g.state = Some(State {
            kind: "rebase",
            step: Some((2, 5)),
        });
        let s = build("git", &facts_with(g), &t).unwrap();
        assert_eq!(s.text(), "main rebasing 2/5 !2");
        assert_eq!(s.bg, Some(Rgb(0x33, 0, 0)));
    }

    #[test]
    fn detached_head_shows_a_short_sha_and_capped_distance() {
        let t = theme("[git]\n");
        let mut g = git(zero());
        g.head = HeadInfo::Detached([0xab; 20]);
        g.ahead_behind = None;
        g.ahead_behind_capped = true;
        assert_eq!(
            build("git", &facts_with(g), &t).unwrap().text(),
            "@abababa \u{21c5} \u{2713}"
        );
    }

    #[test]
    fn git_glyphs_can_be_themed() {
        let t = theme("[git]\nahead = \"^\"\nclean = \"ok\"\nicon = \"B\"\n");
        let mut g = git(zero());
        g.ahead_behind = Some((1, 0));
        assert_eq!(
            build("git", &facts_with(g), &t).unwrap().text(),
            "B main ^1 ok"
        );
    }

    #[test]
    fn small_segments() {
        let t = theme("[time]\nseconds = true\n[user]\n[admin]\nicon = \"A\"\n[venv]\n[node]\n[rust]\n[jobs]\n");
        let f = Facts {
            time: Some(TimeOfDay {
                hour: 9,
                minute: 5,
                second: 3,
            }),
            user: Some("joao".into()),
            host: Some("box".into()),
            ssh: true,
            admin: true,
            venv: Some("proj".into()),
            node: Some(crate::facts::Marker {
                hint: Some("20".into()),
            }),
            rust: Some(crate::facts::Marker::default()),
            jobs: 2,
            ..Facts::default()
        };
        assert_eq!(build("time", &f, &t).unwrap().text(), "09:05:03");
        assert_eq!(build("user", &f, &t).unwrap().text(), "joao@box");
        assert_eq!(build("admin", &f, &t).unwrap().text(), "A admin");
        assert_eq!(build("venv", &f, &t).unwrap().text(), "proj");
        assert_eq!(build("node", &f, &t).unwrap().text(), "node 20");
        assert_eq!(build("rust", &f, &t).unwrap().text(), "rust");
        assert_eq!(build("jobs", &f, &t).unwrap().text(), "\u{2726} 2");
        let local = Facts { ssh: false, ..f };
        assert!(build("user", &local, &t).is_none());
        assert!(build("jobs", &Facts::default(), &t).is_none());
    }

    #[test]
    fn disabled_segments_are_skipped() {
        let t = theme("[path]\nenabled = false\n");
        assert!(build("path", &Facts::default(), &t).is_none());
    }

    #[test]
    fn path_segment_follows_the_theme() {
        let t = theme("[path]\nmax_length = 12\nseparator = \"\\\\\"\n");
        let f = Facts {
            cwd: "/home/u/projects/rusty/src".into(),
            home: Some("/home/u".into()),
            ..Facts::default()
        };
        assert_eq!(build("path", &f, &t).unwrap().text(), "~\\p\\r\\src");
    }
}
