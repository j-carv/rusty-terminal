//! Lays segments out as the prompt text: blocks, pills or powerline arrows on the first line (left side,
//! plus an optional right-aligned side) and the prompt character on the second.

use crate::ansi::{ColorMode, Out, Rgb, Shell, Style};
use crate::facts::Facts;
use crate::segments::{self, palette, Segment};
use crate::theme::{Style as Layout, Theme};
use crate::width::str_width;

/// Output options that are not part of the theme.
#[derive(Debug, Clone, Copy)]
pub struct RenderOpts {
    /// Target shell.
    pub shell: Shell,
    /// Colour depth.
    pub color: ColorMode,
    /// First prompt of the session: no blank line above it.
    pub first: bool,
}

/// Glyphs around and between blocks, resolved from the theme and its layout style.
struct Glyphs {
    cap_left: String,
    cap_right: String,
    separator: String,
    separator_right: String,
    gap: String,
    pad: String,
}

impl Glyphs {
    fn of(t: &Theme) -> Glyphs {
        let layout = t.style();
        let (cap_l, cap_r, sep, gap) = match layout {
            Layout::Plain => ("", "", "", " "),
            Layout::Blocks => ("", "", "", " "),
            Layout::Pill => ("\u{e0b6}", "\u{e0b4}", "", " "),
            Layout::Powerline => ("", "", "\u{e0b0}", ""),
        };
        let pad = " ".repeat(t.uint("theme", "padding", 1) as usize);
        Glyphs {
            cap_left: t.string("theme", "cap_left", cap_l),
            cap_right: t.string("theme", "cap_right", cap_r),
            separator: t.string("theme", "separator", sep),
            separator_right: t.string("theme", "separator_right", "\u{e0b2}"),
            gap: t.string("theme", "gap", gap),
            pad,
        }
    }
}

fn build_all(names: &[String], f: &Facts, t: &Theme) -> Vec<Segment> {
    names
        .iter()
        .filter_map(|n| segments::build(n, f, t))
        .collect()
}

fn write_spans(out: &mut Out, seg: &Segment, bg: Option<Rgb>) {
    for span in &seg.spans {
        let style = Style {
            fg: span.fg.or(seg.fg),
            bg,
            bold: span.bold.unwrap_or(seg.bold),
        };
        out.styled(style, &span.text);
    }
}

/// Draws one side of the first line.
fn draw_side(out: &mut Out, segs: &[Segment], layout: Layout, g: &Glyphs, right_side: bool) {
    if layout == Layout::Powerline {
        draw_chain(out, segs, g, right_side);
        return;
    }
    for (i, seg) in segs.iter().enumerate() {
        if i > 0 {
            out.reset();
            out.text(&g.gap);
        }
        match (layout, seg.bg) {
            (Layout::Plain, _) | (_, None) => write_spans(out, seg, None),
            (_, Some(bg)) => {
                let edge = Style {
                    fg: Some(bg),
                    bg: None,
                    bold: false,
                };
                let body = Style {
                    fg: seg.fg,
                    bg: Some(bg),
                    bold: seg.bold,
                };
                if !g.cap_left.is_empty() {
                    out.styled(edge, &g.cap_left);
                }
                out.styled(body, &g.pad);
                write_spans(out, seg, Some(bg));
                out.styled(body, &g.pad);
                if !g.cap_right.is_empty() {
                    out.styled(edge, &g.cap_right);
                }
            }
        }
    }
}

/// Powerline layout: blocks joined by arrows whose colours blend the neighbours.
fn draw_chain(out: &mut Out, segs: &[Segment], g: &Glyphs, right_side: bool) {
    let mut prev: Option<Rgb> = None;
    for seg in segs {
        let Some(bg) = seg.bg else {
            // A background-less segment ends the chain and is drawn as text.
            if let (Some(p), false) = (prev.take(), right_side) {
                out.styled(
                    Style {
                        fg: Some(p),
                        bg: None,
                        bold: false,
                    },
                    &g.separator,
                );
            }
            out.reset();
            if !g.gap.is_empty() {
                out.text(&g.gap);
            }
            write_spans(out, seg, None);
            continue;
        };
        let body = Style {
            fg: seg.fg,
            bg: Some(bg),
            bold: seg.bold,
        };
        if right_side {
            out.styled(
                Style {
                    fg: Some(bg),
                    bg: prev,
                    bold: false,
                },
                &g.separator_right,
            );
        } else if let Some(p) = prev {
            out.styled(
                Style {
                    fg: Some(p),
                    bg: Some(bg),
                    bold: false,
                },
                &g.separator,
            );
        } else if !g.cap_left.is_empty() {
            out.styled(
                Style {
                    fg: Some(bg),
                    bg: None,
                    bold: false,
                },
                &g.cap_left,
            );
        }
        out.styled(body, &g.pad);
        write_spans(out, seg, Some(bg));
        out.styled(body, &g.pad);
        prev = Some(bg);
    }
    if let (Some(p), false) = (prev, right_side) {
        out.styled(
            Style {
                fg: Some(p),
                bg: None,
                bold: false,
            },
            &g.separator,
        );
    }
}

/// The prompt character in the status colour.
fn prompt_char(t: &Theme, f: &Facts) -> (String, Style) {
    let symbol = t.string("char", "symbol", "\u{276f}");
    let key = if f.status == 0 { "fg_ok" } else { "fg_error" };
    let fallback = if f.status == 0 {
        palette::GREEN
    } else {
        palette::RED
    };
    (
        symbol,
        Style {
            fg: t.color_or("char", key, fallback),
            bg: None,
            bold: t.bool("char", "bold", true),
        },
    )
}

/// Renders the full prompt for `f`.
pub fn render(t: &Theme, f: &Facts, o: &RenderOpts) -> String {
    let g = Glyphs::of(t);
    let layout = t.style();
    let newline = t.bool("theme", "newline", true);
    let mut names = t.list("theme", "left");
    let mut right_names = t.list("theme", "right");
    if !newline {
        // One line: the shell owns what follows the prompt, so `right` continues the left side.
        names.append(&mut right_names);
    }
    let mut left = build_all(&names, f, t);
    let right = build_all(&right_names, f, t);
    let mut out = Out::new(o.color);
    if t.bool("theme", "blank_line", false) && !o.first {
        out.text("\n");
    }
    let mut first_line = Out::new(o.color);
    draw_side(&mut first_line, &left, layout, &g, false);
    let avail = f.width.saturating_sub(1);
    if f.width > 0 && first_line.width() > avail {
        // Too wide for the window: let the path give up the overflow.
        let over = first_line.width() - avail;
        let shown = left
            .iter()
            .find(|s| s.name == "path")
            .and_then(|s| s.spans.last())
            .map_or(0, |sp| str_width(&sp.text));
        let narrow = t.with_override(
            "path",
            "max_length",
            &shown.saturating_sub(over).max(8).to_string(),
        );
        left = build_all(&names, f, &narrow);
        first_line = Out::new(o.color);
        draw_side(&mut first_line, &left, layout, &g, false);
    }
    let mut right_out = Out::new(o.color);
    draw_side(&mut right_out, &right, layout, &g, true);
    let room = f
        .width
        .saturating_sub(first_line.width() + right_out.width() + 1);
    if right_out.width() > 0 && newline && f.width > 0 && room >= 2 {
        first_line.reset();
        first_line.text(&" ".repeat(room));
        first_line.append(right_out);
    }
    let has_line = first_line.width() > 0 || !first_line.pieces().is_empty();
    out.append(first_line);
    let (symbol, style) = prompt_char(t, f);
    if has_line {
        out.reset();
        out.text(if newline { "\n" } else { " " });
    }
    out.styled(style, &symbol);
    out.reset();
    out.text(" ");
    out.finish(o.shell)
}

/// The short prompt that replaces an old one in the scrollback (`print --transient`).
pub fn render_transient(t: &Theme, f: &Facts, o: &RenderOpts) -> String {
    let (symbol, style) = prompt_char(t, f);
    let text = t
        .string("char", "transient", "{char} ")
        .replace("{char}", &symbol);
    let mut out = Out::new(o.color);
    out.styled(style, &text);
    out.reset();
    out.finish(o.shell)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{Counts, GitStatus, HeadInfo};
    use crate::theme::{Theme, BUILTIN};
    use crate::width::{strip_ansi, visible_width};

    fn opts(color: ColorMode) -> RenderOpts {
        RenderOpts {
            shell: Shell::Plain,
            color,
            first: false,
        }
    }

    fn facts() -> Facts {
        Facts {
            cwd: "/home/u/src/rusty".into(),
            home: Some("/home/u".into()),
            width: 80,
            git: Some(GitStatus {
                head: HeadInfo::Branch("main".into()),
                oid: Some([1; 20]),
                upstream: Some("origin/main".into()),
                upstream_gone: false,
                ahead_behind: Some((1, 0)),
                ahead_behind_capped: false,
                state: None,
                stash: 0,
                counts: Counts {
                    staged: Some(0),
                    modified: Some(1),
                    deleted: Some(0),
                    untracked: Some(0),
                    conflicted: Some(0),
                },
            }),
            status: 2,
            duration_ms: Some(5000),
            ..Facts::default()
        }
    }

    fn theme(text: &str) -> Theme {
        Theme::parse("t", text, None).unwrap()
    }

    #[test]
    fn plain_theme_without_colors_is_readable_text() {
        let t = theme("[theme]\nstyle = plain\nnewline = false\nleft = \"path git status\"\n[char]\nsymbol = \">\"\n");
        let s = render(&t, &facts(), &opts(ColorMode::None));
        assert_eq!(s, "~/src/rusty main \u{21e1}1 ~1 \u{2717} 2 > ");
    }

    #[test]
    fn two_line_layout_with_right_side_fills_the_width() {
        let t = theme("[theme]\nstyle = plain\nleft = \"path\"\nright = \"duration\"\n[char]\nsymbol = \">\"\n");
        let s = render(&t, &facts(), &opts(ColorMode::None));
        let lines: Vec<&str> = s.split('\n').collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(visible_width(lines[0]), 79, "one column stays free");
        assert!(lines[0].starts_with("~/src/rusty ") && lines[0].ends_with("5.0s"));
        assert_eq!(lines[1], "> ");
    }

    #[test]
    fn one_line_themes_append_the_right_side_instead_of_dropping_it() {
        let t = theme("[theme]\nstyle = plain\nnewline = false\nleft = \"path\"\nright = \"duration status\"\n[char]\nsymbol = \">\"\n");
        let s = render(&t, &facts(), &opts(ColorMode::None));
        assert_eq!(s, "~/src/rusty 5.0s \u{2717} 2 > ");
        let mut ok = facts();
        ok.status = 0;
        ok.duration_ms = Some(10);
        assert_eq!(render(&t, &ok, &opts(ColorMode::None)), "~/src/rusty > ");
    }

    #[test]
    fn right_side_is_dropped_when_it_does_not_fit_or_width_is_unknown() {
        let t = theme("[theme]\nstyle = plain\nleft = \"path\"\nright = \"duration\"\n[char]\nsymbol = \">\"\n");
        let mut f = facts();
        f.width = 0;
        assert_eq!(render(&t, &f, &opts(ColorMode::None)), "~/src/rusty\n> ");
        f.width = 14;
        assert_eq!(render(&t, &f, &opts(ColorMode::None)), "~/src/rusty\n> ");
    }

    #[test]
    fn wide_characters_keep_the_right_edge_aligned() {
        let t = theme("[theme]\nstyle = plain\nleft = \"path\"\nright = \"duration\"\n");
        let mut f = facts();
        f.cwd = "/home/u/日本語/ação".into();
        let s = render(&t, &f, &opts(ColorMode::None));
        assert_eq!(visible_width(s.split('\n').next().unwrap()), 79);
    }

    #[test]
    fn blocks_are_drawn_with_caps_and_padding() {
        let t = theme("[theme]\nstyle = blocks\ncap_left = \"[\"\ncap_right = \"]\"\nnewline = false\nleft = \"path\"\n[path]\nbg = #102030\nfg = #ffffff\n");
        let s = render(&t, &facts(), &opts(ColorMode::TrueColor));
        assert_eq!(strip_ansi(&s), "[ ~/src/rusty ] \u{276f} ");
        assert!(s.contains("48;2;16;32;48"), "block background is set");
    }

    #[test]
    fn powerline_chains_blocks_with_blended_arrows() {
        let t = theme(
            "[theme]\nstyle = powerline\nnewline = false\nleft = \"path git\"\n[path]\nbg = #102030\n[git]\nbg = #302010\n",
        );
        let s = render(&t, &facts(), &opts(ColorMode::TrueColor));
        let plain = strip_ansi(&s);
        assert!(plain.starts_with(" ~/src/rusty \u{e0b0} main"), "{plain:?}");
        assert!(
            s.contains("38;2;16;32;48;48;2;48;32;16"),
            "arrow is fg=previous bg, bg=next bg"
        );
    }

    #[test]
    fn long_paths_shrink_to_fit_a_narrow_window() {
        let t = theme("[theme]\nstyle = plain\nleft = \"path git\"\n[path]\nmax_length = 60\n");
        let mut f = facts();
        f.cwd = "/home/u/src/rust/some-long-project/crates/engine/src".into();
        f.width = 40;
        let s = render(&t, &f, &opts(ColorMode::None));
        let line = s.split('\n').next().unwrap();
        assert!(visible_width(line) <= 39, "{line:?}");
        assert!(
            line.contains("main"),
            "the segment after the path survives: {line:?}"
        );
        f.width = 0;
        assert!(render(&t, &f, &opts(ColorMode::None))
            .contains("~/src/rust/some-long-project/crates/engine/src"));
    }

    #[test]
    fn prompt_char_follows_the_exit_status() {
        let t = theme("[theme]\nstyle = plain\nleft = \"\"\n[char]\nsymbol = \"$\"\nfg_ok = #00ff00\nfg_error = #ff0000\n");
        let mut f = facts();
        f.status = 0;
        assert!(render(&t, &f, &opts(ColorMode::TrueColor)).contains("38;2;0;255;0"));
        f.status = 1;
        assert!(render(&t, &f, &opts(ColorMode::TrueColor)).contains("38;2;255;0;0"));
    }

    #[test]
    fn blank_line_only_after_the_first_prompt() {
        let t = theme("[theme]\nstyle = plain\nblank_line = true\nleft = \"path\"\n");
        let mut o = opts(ColorMode::None);
        assert!(render(&t, &facts(), &o).starts_with('\n'));
        o.first = true;
        assert!(render(&t, &facts(), &o).starts_with('~'));
    }

    #[test]
    fn transient_prompt_is_the_char_alone() {
        let t = theme("[char]\nsymbol = \">\"\ntransient = \"{char}{char} \"\n");
        assert_eq!(
            render_transient(&t, &facts(), &opts(ColorMode::None)),
            ">> "
        );
    }

    #[test]
    fn bash_output_wraps_every_escape() {
        let t = Theme::load_builtin("rusty", None).unwrap().unwrap();
        let o = RenderOpts {
            shell: Shell::Bash,
            color: ColorMode::TrueColor,
            first: true,
        };
        let s = render(&t, &facts(), &o);
        let bare = s.replace("\\[", "").replace("\\]", "");
        assert_eq!(s.matches("\\[").count(), s.matches("\\]").count());
        assert!(!s.contains("\u{1b}[") || bare.contains("\u{1b}["));
        // Every ESC must sit between \[ and \].
        for (i, _) in s.match_indices('\u{1b}') {
            assert!(s[..i].ends_with("\\["), "unwrapped escape at {i}");
        }
    }

    /// The default theme: arrow-joined blocks on the first line, the prompt character on the
    /// second; the duration and the exit code are blocks of their own, only when they matter.
    #[test]
    fn default_theme_is_arrow_blocks_over_the_prompt_character() {
        let t = Theme::load_builtin(crate::theme::DEFAULT, None)
            .unwrap()
            .unwrap();
        let first = RenderOpts {
            first: true,
            ..opts(ColorMode::TrueColor)
        };
        let plain = |f: &Facts| strip_ansi(&render(&t, f, &first));
        let mut f = facts();
        f.status = 0;
        f.duration_ms = Some(1999);
        let arrow = '\u{e0b0}';
        let lines = |f: &Facts| plain(f).lines().map(str::to_string).collect::<Vec<_>>();
        let quick = lines(&f);
        assert_eq!(quick.len(), 2, "{quick:?}");
        assert!(quick[0].starts_with(&format!(" ~/src/rusty {arrow} main")));
        assert_eq!(
            quick[0].matches(arrow).count(),
            2,
            "path and git: {quick:?}"
        );
        assert_eq!(quick[1], "\u{276f} ");
        // No glyph outside standard Unicode but the arrow, which Rusty draws itself.
        let private = |c: char| ('\u{e000}'..='\u{f8ff}').contains(&c) && c != arrow;
        assert!(!plain(&f).contains(private));
        // A slow command and a failed one get a block each.
        f.duration_ms = Some(14_000);
        f.status = 101;
        let slow = lines(&f);
        assert_eq!(slow[0].matches(arrow).count(), 4, "{slow:?}");
        assert!(slow[0].contains(" 14s ") && slow[0].contains(" \u{2717} 101 "));
        // The path block is rust-orange with dark text; the character turns red on failure.
        let raw = render(&t, &f, &first);
        assert!(raw.contains("38;2;22;24;29;48;2;232;116;59m ~/src/rusty"));
        assert!(raw.contains("1;38;2;229;83;75m\u{276f}"));
    }

    /// The `quiet` theme is a calm single line; extras appear only when they matter.
    #[test]
    fn quiet_theme_is_a_one_liner() {
        let t = Theme::load_builtin("quiet", None).unwrap().unwrap();
        let first = RenderOpts {
            first: true,
            ..opts(ColorMode::TrueColor)
        };
        let plain = |f: &Facts| strip_ansi(&render(&t, f, &first));
        // A blank line separates later prompts from the output above them.
        assert!(render(&t, &facts(), &opts(ColorMode::None)).starts_with('\n'));
        let mut f = facts();
        f.status = 0;
        f.duration_ms = Some(4999);
        f.time = Some(crate::sys::TimeOfDay {
            hour: 9,
            minute: 41,
            second: 0,
        });
        f.venv = Some("api".into());
        f.node = Some(crate::facts::Marker::default());
        f.jobs = 2;
        f.user = Some("demo".into());
        f.host = Some("box".into());
        // Dirty (one marker, no counters), ahead (an arrow, no count); nothing else.
        assert_eq!(plain(&f), "~/src/rusty main* \u{21e1} \u{276f} ");
        // Slower than 5 s: the duration shows up; the exit code only when it is non-zero.
        f.duration_ms = Some(5000);
        assert_eq!(plain(&f), "~/src/rusty main* \u{21e1} 5.0s \u{276f} ");
        f.status = 1;
        assert_eq!(
            plain(&f),
            "~/src/rusty main* \u{21e1} 5.0s \u{2717} 1 \u{276f} "
        );
        // SSH adds user@host; an elevated process adds a tiny star.
        f.ssh = true;
        f.admin = true;
        assert!(plain(&f).starts_with("\u{2605} demo@box ~/src/rusty"));
        assert!(!plain(&f).contains('\n'), "a single line");
        // The prompt character turns red on failure and uses the accent on success.
        let ok = Facts { status: 0, ..f };
        assert!(render(&t, &ok, &first).contains("1;38;2;232;116;59m\u{276f}"));
    }

    #[test]
    fn every_builtin_theme_renders_in_every_color_mode() {
        for (name, _) in BUILTIN {
            let t = Theme::load_builtin(name, None).unwrap().unwrap();
            for mode in [ColorMode::TrueColor, ColorMode::Ansi256, ColorMode::None] {
                let s = render(&t, &facts(), &opts(mode));
                assert!(s.contains('~'), "{name}: path is shown");
                if mode == ColorMode::None {
                    assert!(!s.contains('\u{1b}'), "{name}: no escapes without colour");
                }
            }
        }
    }
}
