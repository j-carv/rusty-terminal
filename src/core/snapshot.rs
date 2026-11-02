//! Text snapshot of a [`Grid`], the format of `tests/golden/*.out`.
//!
//! ```text
//! size 80x24
//! cursor 3,5 pending-wrap        (0-based row,col; suffix only when the wrap is pending)
//! modes alt-screen origin ...    (only modes that differ from the defaults)
//! region 2-10                    (0-based inclusive scroll region, only when not full screen)
//! title "text"                   (only when set)
//! bell 2                         (only when BEL was received)
//! cwd "C:\\Users\\x"              (only when the shell reported a directory; `cwd-host` too)
//! --- text
//! <one line per row, trailing spaces trimmed, wide spacers omitted>
//! --- attrs
//! r3 c0-4 fg=1 bold              (runs of cells whose style is not the default)
//! --- wrapped                    (only when set: rows soft-wrapped into the next one)
//! 0 2
//! --- scrollback                 (only when not empty: oldest line first)
//! --- responses                  (only when not empty: bytes queued for the PTY)
//! --- clipboard                  (only when not empty: OSC 52 requests)
//! --- marks                      (only when not empty: `L<abs line> <A|B|C|D> [exit]`)
//! --- commands                   (only when not empty: queued OSC 133 `C` and `D` events)
//! ```

use std::fmt::Write;

use crate::core::grid::{Cell, CursorShape, Grid, MouseEncoding, MouseMode};
use crate::core::style::{attr, Color, Style, Underline};

fn color(c: Color) -> Option<String> {
    match c {
        Color::Default => None,
        Color::Indexed(n) => Some(n.to_string()),
        Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
    }
}

impl Grid {
    /// Describes a style the way the `--- attrs` section prints it.
    pub fn describe_style(&self, style: &Style) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (name, c) in [("fg", style.fg), ("bg", style.bg), ("ulc", style.ul_color)] {
            if let Some(v) = color(c) {
                parts.push(format!("{name}={v}"));
            }
        }
        let flags = [
            (attr::BOLD, "bold"),
            (attr::DIM, "dim"),
            (attr::ITALIC, "italic"),
            (attr::BLINK, "blink"),
            (attr::INVERSE, "inverse"),
            (attr::HIDDEN, "hidden"),
            (attr::STRIKE, "strike"),
            (attr::OVERLINE, "overline"),
        ];
        for (flag, name) in flags {
            if style.has(flag) {
                parts.push(name.to_string());
            }
        }
        match style.underline {
            Underline::None => {}
            Underline::Single => parts.push("underline".into()),
            Underline::Double => parts.push("underline=double".into()),
            Underline::Curly => parts.push("underline=curly".into()),
            Underline::Dotted => parts.push("underline=dotted".into()),
            Underline::Dashed => parts.push("underline=dashed".into()),
        }
        if let Some(link) = self.link(style.link) {
            parts.push(format!("link={}", link.uri));
            if !link.id.is_empty() {
                parts.push(format!("linkid={}", link.id));
            }
        }
        parts.join(" ")
    }

    fn row_text(&self, cells: &[Cell]) -> String {
        let mut s = String::new();
        for &c in cells {
            self.push_cell_text(c, &mut s);
        }
        s.truncate(s.trim_end_matches(' ').len());
        s
    }

    fn mode_tokens(&self) -> Vec<String> {
        let m = &self.modes;
        let mut t: Vec<String> = Vec::new();
        let mut flag = |on: bool, name: &str| {
            if on {
                t.push(name.to_string());
            }
        };
        flag(self.alt_active, "alt-screen");
        flag(m.origin, "origin");
        flag(!m.autowrap, "no-autowrap");
        flag(m.insert, "insert");
        flag(m.newline, "newline");
        flag(!m.cursor_visible, "cursor-hidden");
        flag(!m.cursor_blink, "cursor-steady");
        flag(m.app_cursor_keys, "app-cursor");
        flag(m.app_keypad, "app-keypad");
        flag(m.bracketed_paste, "bracketed-paste");
        flag(m.sync_output, "sync-output");
        flag(m.focus_events, "focus-events");
        flag(m.reverse_video, "reverse-video");
        flag(m.alt_scroll, "alt-scroll");
        match m.cursor_shape {
            CursorShape::Block => {}
            CursorShape::Underline => t.push("cursor=underline".into()),
            CursorShape::Bar => t.push("cursor=bar".into()),
        }
        match m.mouse {
            MouseMode::Off => {}
            MouseMode::X10 => t.push("mouse=x10".into()),
            MouseMode::Normal => t.push("mouse=normal".into()),
            MouseMode::Button => t.push("mouse=button".into()),
            MouseMode::Any => t.push("mouse=any".into()),
        }
        match m.mouse_encoding {
            MouseEncoding::X10 => {}
            MouseEncoding::Utf8 => t.push("mouse-enc=utf8".into()),
            MouseEncoding::Sgr if m.mouse_pixels => t.push("mouse-enc=sgr-pixels".into()),
            MouseEncoding::Sgr => t.push("mouse-enc=sgr".into()),
            MouseEncoding::Urxvt => t.push("mouse-enc=urxvt".into()),
        }
        t
    }

    fn attr_runs(&self, out: &mut String) {
        for r in 0..self.rows {
            let cells = &self.row(r).cells;
            let mut c = 0;
            while c < cells.len() {
                let id = cells[c].style;
                let mut end = c;
                while end + 1 < cells.len() && cells[end + 1].style == id {
                    end += 1;
                }
                if id != 0 {
                    let range = if end == c {
                        format!("c{c}")
                    } else {
                        format!("c{c}-{end}")
                    };
                    let desc = self.describe_style(self.style(id));
                    let _ = writeln!(out, "r{r} {range} {desc}");
                }
                c = end + 1;
            }
        }
    }

    /// Renders the active screen and terminal state as text (see the module docs).
    pub fn snapshot(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "size {}x{}", self.cols, self.rows);
        let pending = if self.cur.pending_wrap {
            " pending-wrap"
        } else {
            ""
        };
        let _ = writeln!(out, "cursor {},{}{pending}", self.cur.row, self.cur.col);
        let tokens = self.mode_tokens();
        if !tokens.is_empty() {
            let _ = writeln!(out, "modes {}", tokens.join(" "));
        }
        if (self.top, self.bottom) != (0, self.rows - 1) {
            let _ = writeln!(out, "region {}-{}", self.top, self.bottom);
        }
        if !self.title.is_empty() {
            let _ = writeln!(out, "title {:?}", self.title);
        }
        if self.bell_count > 0 {
            let _ = writeln!(out, "bell {}", self.bell_count);
        }
        if let Some(cwd) = &self.cwd {
            let _ = writeln!(out, "cwd {cwd:?}");
        }
        if let Some(host) = &self.cwd_host {
            let _ = writeln!(out, "cwd-host {host:?}");
        }
        out.push_str("--- text\n");
        for r in 0..self.rows {
            out.push_str(&self.row_text(&self.row(r).cells));
            out.push('\n');
        }
        out.push_str("--- attrs\n");
        self.attr_runs(&mut out);
        let wrapped: Vec<String> = (0..self.rows)
            .filter(|&r| self.row(r).wrapped)
            .map(|r| r.to_string())
            .collect();
        if !wrapped.is_empty() {
            let _ = writeln!(out, "--- wrapped\n{}", wrapped.join(" "));
        }
        if !self.scrollback.is_empty() {
            out.push_str("--- scrollback\n");
            self.scrollback.for_each_line(|cells, _| {
                out.push_str(&self.row_text(cells));
                out.push('\n');
            });
        }
        if !self.pending_responses.is_empty() {
            out.push_str("--- responses\n");
            out.push_str(&escape_bytes(&self.pending_responses));
            out.push('\n');
        }
        if !self.clipboard_requests.is_empty() {
            out.push_str("--- clipboard\n");
            for req in &self.clipboard_requests {
                let _ = writeln!(out, "{} {}", req.selection, req.data);
            }
        }
        self.shell_sections(&mut out);
        out
    }

    /// The `marks` and `commands` sections.
    fn shell_sections(&self, out: &mut String) {
        if self.mark_count() > 0 {
            out.push_str("--- marks\n");
            for (line, kind, exit) in self.marks_in(0..u64::MAX) {
                let _ = write!(out, "L{line} {}", kind.letter());
                if let Some(code) = exit {
                    let _ = write!(out, " {code}");
                }
                out.push('\n');
            }
        }
        if !self.command_started.is_empty() || !self.command_finished.is_empty() {
            out.push_str("--- commands\n");
            for c in &self.command_started {
                let _ = writeln!(out, "start #{} L{}", c.seq, c.line);
            }
            for c in &self.command_finished {
                let seq = c.seq.map_or("-".to_string(), |s| format!("#{s}"));
                let exit = c.exit.map_or("-".to_string(), |e| e.to_string());
                let _ = writeln!(out, "finish {seq} exit={exit} L{}", c.line);
            }
        }
    }
}

/// Bytes in the `.in` notation (`\e`, `\xNN`), for readable response dumps.
fn escape_bytes(bytes: &[u8]) -> String {
    let mut s = String::new();
    for &b in bytes {
        match b {
            0x1B => s.push_str("\\e"),
            b'\\' => s.push_str("\\\\"),
            0x20..=0x7E => s.push(b as char),
            _ => {
                let _ = write!(s, "\\x{b:02x}");
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use crate::core::vt::Terminal;

    #[test]
    fn snapshot_layout() {
        let mut t = Terminal::new(6, 2);
        t.feed(b"\x1b[1;31mhi\x1b[0m!");
        let snap = t.grid.snapshot();
        assert_eq!(
            snap,
            "size 6x2\ncursor 0,3\n--- text\nhi!\n\n--- attrs\nr0 c0-1 fg=1 bold\n"
        );
    }

    #[test]
    fn escape_bytes_notation() {
        assert_eq!(super::escape_bytes(b"\x1b[1;1R\x07\\"), "\\e[1;1R\\x07\\\\");
    }
}
