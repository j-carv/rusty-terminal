//! Applies parser actions to the grid (xterm-compatible semantics).

use crate::core::grid::{
    Charset, ClipboardRequest, CursorShape, Grid, MouseEncoding, MouseMode, MAX_LINK_ID,
    MAX_LINK_URI,
};
use crate::core::input::kitty_query_response;
use crate::core::style::{attr, Color, Style, Underline};
use crate::core::vt::kitty::KittyFlags;
use crate::core::vt::parser::{Params, Perform};

const MAX_TITLE_CHARS: usize = 1024;
const MAX_PENDING_CLIPBOARD: usize = 4;
/// Upper bound for one REP; more would only re-scroll the same text.
const MAX_REPEAT: usize = 65_535;

const DA2_REPLY: &[u8] = b"\x1b[>0;10;1c";
const XTVERSION_REPLY: &[u8] = b"\x1bP>|rterm 0.1\x1b\\";

impl Perform for Grid {
    fn print(&mut self, c: char) {
        self.maybe_collect_garbage();
        self.put_char(c);
    }

    fn print_ascii(&mut self, run: &[u8]) {
        self.maybe_collect_garbage();
        self.put_ascii(run);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => self.bell_count = self.bell_count.wrapping_add(1),
            0x08 => self.cursor_back(1),
            0x09 => self.tab_forward(1),
            0x0A..=0x0C => {
                self.index();
                if self.modes.newline {
                    self.carriage_return();
                }
            }
            0x0D => self.carriage_return(),
            0x0E => self.gl = 1,
            0x0F => self.gl = 0,
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], byte: u8) {
        match (intermediates, byte) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'D') => self.index(),
            ([], b'E') => {
                self.carriage_return();
                self.index();
            }
            ([], b'H') => self.set_tab(),
            ([], b'M') => self.reverse_index(),
            ([], b'c') => self.reset(),
            ([], b'=') => self.modes.app_keypad = true,
            ([], b'>') => self.modes.app_keypad = false,
            ([b'#'], b'8') => self.alignment_pattern(),
            ([b'('], c) => self.charsets[0] = charset_for(c),
            ([b')'], c) => self.charsets[1] = charset_for(c),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], action: u8) {
        self.maybe_collect_garbage();
        match (intermediates, action) {
            ([], b'm') => self.sgr(params),
            ([], b'h') => self.set_ansi_modes(params, true),
            ([], b'l') => self.set_ansi_modes(params, false),
            ([b'?'], b'h') => params.iter().for_each(|g| self.set_dec_mode(g[0], true)),
            ([b'?'], b'l') => params.iter().for_each(|g| self.set_dec_mode(g[0], false)),
            ([], _) => self.csi_plain(params, action),
            ([b'?'], b'J') => self.erase_display(params.raw(0) as usize),
            ([b'?'], b'K') => self.erase_line(params.raw(0) as usize),
            ([b'?'], b'n') => self.device_status_private(params.raw(0)),
            ([b'?', b'$'], b'p') => self.report_mode(params.raw(0), true),
            ([b'$'], b'p') => self.report_mode(params.raw(0), false),
            ([b'>'], b'c') => self.pending_responses.extend_from_slice(DA2_REPLY),
            ([b'>'], b'q') => self.pending_responses.extend_from_slice(XTVERSION_REPLY),
            ([b'!'], b'p') => self.soft_reset(),
            ([b' '], b'q') => self.set_cursor_style(params.raw(0)),
            ([b'='], b'u') => self.kitty_mut().set(params.raw(0), params.arg(1, 1)),
            ([b'>'], b'u') => self.kitty_mut().push(params.raw(0)),
            ([b'<'], b'u') => self.kitty_mut().pop(params.arg(0, 1)),
            ([b'?'], b'u') => self.kitty_query(),
            ([b'?'], b'S') => self.graphics_attribute_query(params),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let Some(cmd) = params.first().and_then(|p| parse_number(p)) else {
            return;
        };
        match cmd {
            0 | 2 => self.set_title(&params[1..]),
            7 => self.osc_cwd_url(&params[1..]),
            8 => self.set_hyperlink(&params[1..]),
            9 => self.osc_9(&params[1..]),
            52 => self.request_clipboard(&params[1..]),
            133 => self.osc_shell_mark(&params[1..]),
            777 => self.osc_777(&params[1..]),
            _ => {}
        }
    }

    fn dcs_hook(&mut self, params: &Params, intermediates: &[u8], action: u8) {
        self.graphics_dcs_hook(params, intermediates, action);
    }

    fn dcs_put(&mut self, byte: u8) {
        self.gfx.sixel_put(byte);
    }

    fn dcs_unhook(&mut self) {
        self.graphics_dcs_unhook();
    }

    fn apc_start(&mut self) {
        self.gfx.apc_start();
    }

    fn apc_put(&mut self, byte: u8) {
        self.gfx.apc_put(byte);
    }

    fn apc_end(&mut self, cancelled: bool) {
        self.graphics_apc_end(cancelled);
    }
}

fn charset_for(final_byte: u8) -> Charset {
    if final_byte == b'0' {
        Charset::Graphics
    } else {
        Charset::Ascii
    }
}

fn parse_number(bytes: &[u8]) -> Option<u32> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.join(&b';')
}

impl Grid {
    /// CSI sequences without intermediates (except `m`, `h`, `l`, handled by the caller).
    fn csi_plain(&mut self, p: &Params, action: u8) {
        let n = p.arg(0, 1);
        let (row, col) = (self.cur.row, self.cur.col);
        match action {
            b'A' => self.cursor_up(n),
            b'B' | b'e' => self.cursor_down(n),
            b'C' | b'a' => self.cursor_forward(n),
            b'D' => self.cursor_back(n),
            b'E' => {
                self.cursor_down(n);
                self.carriage_return();
            }
            b'F' => {
                self.cursor_up(n);
                self.carriage_return();
            }
            b'G' | b'`' => self.move_to(row, n - 1),
            b'H' | b'f' => self.move_to_origin_relative(n - 1, p.arg(1, 1) - 1),
            b'd' => {
                self.move_to_origin_relative(n - 1, col);
            }
            b'I' => self.tab_forward(n),
            b'Z' => self.tab_back(n),
            b'J' => self.erase_display(p.raw(0) as usize),
            b'K' => self.erase_line(p.raw(0) as usize),
            b'@' => self.insert_chars(n),
            b'P' => self.delete_chars(n),
            b'X' => self.erase_chars(n),
            b'L' => self.insert_lines(n),
            b'M' => self.delete_lines(n),
            b'S' if p.len() <= 1 => self.scroll_up(n),
            b'T' if p.len() <= 1 => self.scroll_down(n),
            b'b' => self.repeat_last(n),
            b'c' if p.raw(0) == 0 => self.primary_device_attributes(),
            b'g' => match p.raw(0) {
                0 => self.clear_tab(),
                3 => self.clear_all_tabs(),
                _ => {}
            },
            b'n' => self.device_status(p.raw(0)),
            b'r' => {
                let top = p.arg(0, 1) - 1;
                let bottom = p.arg(1, self.rows).min(self.rows) - 1;
                self.set_scroll_region(top, bottom);
            }
            b's' => self.save_cursor(),
            b'u' => self.restore_cursor(),
            b't' => self.window_report(p.raw(0)),
            _ => {}
        }
    }

    fn repeat_last(&mut self, n: usize) {
        if let Some(c) = self.last_char {
            for _ in 0..n.min(MAX_REPEAT) {
                self.put_char(c);
            }
        }
    }

    // ----- kitty keyboard protocol -----

    /// The flags and stack of the active screen.
    fn kitty_mut(&mut self) -> &mut KittyFlags {
        &mut self.kitty[usize::from(self.alt_active)]
    }

    /// `CSI ? u`: reports the flags of the active screen as `CSI ? flags u`.
    fn kitty_query(&mut self) {
        let reply = kitty_query_response(self.kitty_flags());
        self.pending_responses.extend_from_slice(&reply);
    }

    // ----- reports -----

    fn device_status(&mut self, ps: u16) {
        match ps {
            5 => self.pending_responses.extend_from_slice(b"\x1b[0n"),
            6 => {
                let (row, col) = self.report_position();
                let reply = format!("\x1b[{row};{col}R");
                self.pending_responses.extend_from_slice(reply.as_bytes());
            }
            _ => {}
        }
    }

    fn device_status_private(&mut self, ps: u16) {
        if ps == 6 {
            let (row, col) = self.report_position();
            let reply = format!("\x1b[?{row};{col};1R");
            self.pending_responses.extend_from_slice(reply.as_bytes());
        }
    }

    /// 1-based cursor position, relative to the scroll region under DECOM.
    fn report_position(&self) -> (usize, usize) {
        let base = if self.modes.origin { self.top } else { 0 };
        (self.cur.row.saturating_sub(base) + 1, self.cur.col + 1)
    }

    fn window_report(&mut self, ps: u16) {
        let (cw, ch) = self.gfx.cell_size();
        let (kind, a, b) = match ps {
            14 | 15 => (
                if ps == 14 { 4 } else { 5 },
                self.rows as u32 * ch,
                self.cols as u32 * cw,
            ),
            16 => (6, ch, cw),
            18 => (8, self.rows as u32, self.cols as u32),
            19 => (9, self.rows as u32, self.cols as u32),
            _ => return,
        };
        let reply = format!("\x1b[{kind};{a};{b}t");
        self.pending_responses.extend_from_slice(reply.as_bytes());
    }

    /// DECRQM: `CSI ? Ps $ p` (private) or `CSI Ps $ p` (ANSI).
    fn report_mode(&mut self, mode: u16, private: bool) {
        let state = if private {
            self.dec_mode_state(mode)
        } else {
            match mode {
                4 => 1 + u8::from(!self.modes.insert),
                20 => 1 + u8::from(!self.modes.newline),
                _ => 0,
            }
        };
        let marker = if private { "?" } else { "" };
        let reply = format!("\x1b[{marker}{mode};{state}$y");
        self.pending_responses.extend_from_slice(reply.as_bytes());
    }

    // ----- modes -----

    fn set_ansi_modes(&mut self, params: &Params, on: bool) {
        for g in params.iter() {
            match g[0] {
                4 => self.modes.insert = on,
                20 => self.modes.newline = on,
                _ => {}
            }
        }
    }

    fn set_mouse(&mut self, mode: MouseMode, on: bool) {
        if on {
            self.modes.mouse = mode;
        } else if self.modes.mouse == mode {
            self.modes.mouse = MouseMode::Off;
        }
    }

    /// Modes 1005, 1006 and 1015 pick the coordinate format; the last one set wins, as in
    /// xterm, and resetting one that is not the active format changes nothing.
    fn set_mouse_encoding(&mut self, enc: MouseEncoding, on: bool) {
        let m = &mut self.modes;
        let active = m.mouse_encoding == enc && !m.mouse_pixels;
        if on {
            m.mouse_encoding = enc;
            m.mouse_pixels = false;
        } else if active {
            m.mouse_encoding = MouseEncoding::X10;
        }
    }

    /// Mode 1016: SGR reports with pixel coordinates. The grid keeps `Sgr` as the format (so
    /// a host that only knows cells still gets valid SGR reports) and flags the pixels.
    fn set_mouse_pixels(&mut self, on: bool) {
        let m = &mut self.modes;
        if on {
            m.mouse_encoding = MouseEncoding::Sgr;
            m.mouse_pixels = true;
        } else if m.mouse_pixels {
            m.mouse_encoding = MouseEncoding::X10;
            m.mouse_pixels = false;
        }
    }

    fn set_dec_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.modes.app_cursor_keys = on,
            5 => {
                self.modes.reverse_video = on;
                self.mark_all_dirty();
            }
            6 => {
                self.modes.origin = on;
                self.home();
            }
            7 => self.modes.autowrap = on,
            9 => self.set_mouse(MouseMode::X10, on),
            12 => self.modes.cursor_blink = on,
            25 => self.modes.cursor_visible = on,
            47 => self.switch_screen(on, false),
            1000 => self.set_mouse(MouseMode::Normal, on),
            1002 => self.set_mouse(MouseMode::Button, on),
            1003 => self.set_mouse(MouseMode::Any, on),
            1004 => self.modes.focus_events = on,
            1005 => self.set_mouse_encoding(MouseEncoding::Utf8, on),
            1006 => self.set_mouse_encoding(MouseEncoding::Sgr, on),
            1007 => self.modes.alt_scroll = on,
            1015 => self.set_mouse_encoding(MouseEncoding::Urxvt, on),
            1016 => self.set_mouse_pixels(on),
            1047 => self.switch_screen(on, !on),
            1048 => {
                if on {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            1049 => {
                if on && !self.alt_active {
                    self.save_cursor();
                    self.switch_screen(true, true);
                } else if !on && self.alt_active {
                    self.switch_screen(false, false);
                    self.restore_cursor();
                }
            }
            2004 => self.modes.bracketed_paste = on,
            2026 => self.modes.sync_output = on,
            9001 => self.modes.win32_input = on,
            _ => {}
        }
    }

    /// DECRQM answer: 0 unknown, 1 set, 2 reset.
    fn dec_mode_state(&self, mode: u16) -> u8 {
        let m = &self.modes;
        let on = match mode {
            1 => m.app_cursor_keys,
            5 => m.reverse_video,
            6 => m.origin,
            7 => m.autowrap,
            9 => m.mouse == MouseMode::X10,
            12 => m.cursor_blink,
            25 => m.cursor_visible,
            47 | 1047 | 1049 => self.alt_active,
            1000 => m.mouse == MouseMode::Normal,
            1002 => m.mouse == MouseMode::Button,
            1003 => m.mouse == MouseMode::Any,
            1004 => m.focus_events,
            1005 => m.mouse_encoding == MouseEncoding::Utf8,
            1006 => m.mouse_encoding == MouseEncoding::Sgr && !m.mouse_pixels,
            1007 => m.alt_scroll,
            1015 => m.mouse_encoding == MouseEncoding::Urxvt,
            1016 => m.mouse_pixels,
            2004 => m.bracketed_paste,
            2026 => m.sync_output,
            9001 => m.win32_input,
            _ => return 0,
        };
        1 + u8::from(!on)
    }

    /// DECSCUSR.
    fn set_cursor_style(&mut self, ps: u16) {
        let (shape, blink) = match ps {
            0 | 1 => (CursorShape::Block, true),
            2 => (CursorShape::Block, false),
            3 => (CursorShape::Underline, true),
            4 => (CursorShape::Underline, false),
            5 => (CursorShape::Bar, true),
            6 => (CursorShape::Bar, false),
            _ => return,
        };
        self.modes.cursor_shape = shape;
        self.modes.cursor_blink = blink;
    }

    // ----- OSC -----

    fn set_title(&mut self, parts: &[&[u8]]) {
        let raw = join(parts);
        self.title = String::from_utf8_lossy(&raw)
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TITLE_CHARS)
            .collect();
        self.title_changed = true;
    }

    /// OSC 8 ; params ; URI. An empty URI ends the link.
    fn set_hyperlink(&mut self, parts: &[&[u8]]) {
        let uri = parts.get(1..).map(join).unwrap_or_default();
        // A target past the limit is no link (the text still prints).
        self.pen.link = if uri.is_empty() || uri.len() > MAX_LINK_URI {
            0
        } else {
            let params =
                String::from_utf8_lossy(parts.first().copied().unwrap_or(b"")).into_owned();
            let id = params
                .split(':')
                .find_map(|kv| kv.strip_prefix("id="))
                .unwrap_or("");
            let id = &id[..id.floor_char_boundary(MAX_LINK_ID)];
            self.intern_link(id, &String::from_utf8_lossy(&uri))
        };
        self.sync_pen();
    }

    /// OSC 52 ; selection ; base64-data (or `?` to read). Queued for the platform layer.
    fn request_clipboard(&mut self, parts: &[&[u8]]) {
        if parts.len() < 2 || self.clipboard_requests.len() >= MAX_PENDING_CLIPBOARD {
            return;
        }
        self.clipboard_requests.push(ClipboardRequest {
            selection: String::from_utf8_lossy(parts[0]).into_owned(),
            data: String::from_utf8_lossy(&join(&parts[1..])).into_owned(),
        });
    }

    // ----- SGR -----

    fn sgr(&mut self, params: &Params) {
        if params.is_empty() {
            self.reset_pen();
        }
        let mut i = 0;
        while i < params.len() {
            let g = params.group(i);
            let code = g[0];
            i += 1;
            match code {
                0 => self.reset_pen(),
                1 => self.pen.set(attr::BOLD, true),
                2 => self.pen.set(attr::DIM, true),
                3 => self.pen.set(attr::ITALIC, true),
                4 => self.set_underline(g),
                5 | 6 => self.pen.set(attr::BLINK, true),
                7 => self.pen.set(attr::INVERSE, true),
                8 => self.pen.set(attr::HIDDEN, true),
                9 => self.pen.set(attr::STRIKE, true),
                21 => self.pen.underline = Underline::Double,
                22 => {
                    self.pen.set(attr::BOLD, false);
                    self.pen.set(attr::DIM, false);
                }
                23 => self.pen.set(attr::ITALIC, false),
                24 => self.pen.underline = Underline::None,
                25 => self.pen.set(attr::BLINK, false),
                27 => self.pen.set(attr::INVERSE, false),
                28 => self.pen.set(attr::HIDDEN, false),
                29 => self.pen.set(attr::STRIKE, false),
                30..=37 => self.pen.fg = Color::Indexed((code - 30) as u8),
                38 | 48 | 58 => {
                    let (color, used) = extended_color(params, i - 1);
                    i += used;
                    if let Some(c) = color {
                        match code {
                            38 => self.pen.fg = c,
                            48 => self.pen.bg = c,
                            _ => self.pen.ul_color = c,
                        }
                    }
                }
                39 => self.pen.fg = Color::Default,
                40..=47 => self.pen.bg = Color::Indexed((code - 40) as u8),
                49 => self.pen.bg = Color::Default,
                53 => self.pen.set(attr::OVERLINE, true),
                55 => self.pen.set(attr::OVERLINE, false),
                59 => self.pen.ul_color = Color::Default,
                90..=97 => self.pen.fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => self.pen.bg = Color::Indexed((code - 100 + 8) as u8),
                _ => {}
            }
        }
        self.sync_pen();
    }

    /// SGR 0 keeps the OSC 8 hyperlink: it is independent state.
    fn reset_pen(&mut self) {
        self.pen = Style {
            link: self.pen.link,
            ..Style::default()
        };
    }

    /// SGR 4, optionally `4:n` with a style subparameter.
    fn set_underline(&mut self, g: &[u16]) {
        self.pen.underline = match g.get(1) {
            None | Some(1) => Underline::Single,
            Some(0) => Underline::None,
            Some(2) => Underline::Double,
            Some(3) => Underline::Curly,
            Some(4) => Underline::Dotted,
            Some(5) => Underline::Dashed,
            Some(_) => self.pen.underline,
        };
    }
}

/// Parses the color after SGR 38 / 48 / 58 at group `idx`. Returns the color (if valid)
/// and how many following groups were consumed (semicolon form only).
fn extended_color(params: &Params, idx: usize) -> (Option<Color>, usize) {
    let g = params.group(idx);
    if g.len() > 1 {
        // Colon form: 38:5:n, 38:2:r:g:b or 38:2:colorspace:r:g:b.
        let color = match g[1] {
            5 => g
                .get(2)
                .and_then(|&n| u8::try_from(n).ok())
                .map(Color::Indexed),
            2 => match g.len() {
                5 => rgb(g[2], g[3], g[4]),
                n if n >= 6 => rgb(g[3], g[4], g[5]),
                _ => None,
            },
            _ => None,
        };
        return (color, 0);
    }
    let remaining = params.len() - idx - 1;
    match params.raw(idx + 1) {
        5 if remaining >= 2 => (
            u8::try_from(params.raw(idx + 2)).ok().map(Color::Indexed),
            2,
        ),
        2 if remaining >= 4 => (
            rgb(
                params.raw(idx + 2),
                params.raw(idx + 3),
                params.raw(idx + 4),
            ),
            4,
        ),
        // Truncated 5 / 2 forms swallow what is left; an unknown mode only itself.
        5 | 2 => (None, remaining),
        _ => (None, remaining.min(1)),
    }
}

fn rgb(r: u16, g: u16, b: u16) -> Option<Color> {
    Some(Color::Rgb(
        u8::try_from(r).ok()?,
        u8::try_from(g).ok()?,
        u8::try_from(b).ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use crate::core::style::Color;
    use crate::core::vt::Terminal;

    fn term(cols: usize, rows: usize, input: &[u8]) -> Terminal {
        let mut t = Terminal::new(cols, rows);
        t.feed(input);
        t
    }

    #[test]
    fn dirty_rows_follow_changes() {
        let mut t = term(10, 5, b"");
        assert!(t.grid.any_dirty()); // a fresh grid is fully dirty
        t.grid.clear_dirty();
        assert!(!t.grid.any_dirty());
        t.feed(b"\x1b[3;1Hx");
        assert_eq!(t.grid.dirty_rows().collect::<Vec<_>>(), [2]);
        t.grid.clear_dirty();
        t.feed(b"\x1b[2;4r\x1b[4;1H\n");
        assert_eq!(t.grid.dirty_rows().collect::<Vec<_>>(), [1, 2, 3]);
        t.grid.clear_dirty();
        t.feed(b"\x1b[?1049h");
        assert_eq!(t.grid.dirty_rows().count(), 5);
        t.grid.clear_dirty();
        t.resize(10, 70);
        assert_eq!(t.grid.dirty_rows().count(), 70);
    }

    #[test]
    fn cursor_style_and_flags() {
        let t = term(10, 2, b"\x1b[5 q\x1b[?2004h\x1b[?1004h\x1b=");
        assert!(t.grid.modes.cursor_blink);
        assert_eq!(
            t.grid.modes.cursor_shape,
            crate::core::grid::CursorShape::Bar
        );
        assert!(
            t.grid.modes.bracketed_paste && t.grid.modes.focus_events && t.grid.modes.app_keypad
        );
    }

    #[test]
    fn title_and_clipboard_are_exposed() {
        let t = term(10, 2, b"\x1b]2;hello\x07\x1b]52;c;QUJD\x07");
        assert_eq!(t.grid.title, "hello");
        assert!(t.grid.title_changed);
        assert_eq!(t.grid.clipboard_requests.len(), 1);
        assert_eq!(t.grid.clipboard_requests[0].data, "QUJD");
    }

    #[test]
    fn style_table_is_garbage_collected() {
        let mut t = Terminal::new(20, 2);
        t.grid.set_scrollback_limit(0); // lines kept there would keep their styles alive
        let mut last = (0, 0, 0);
        for i in 0..30_000u32 {
            let (r, g, b) = ((i & 255) as u8, ((i >> 8) & 255) as u8, 7);
            last = (r, g, b);
            t.feed(format!("\x1b[38;2;{r};{g};{b}mX").as_bytes());
        }
        assert!(
            t.grid.style_table_len() <= 8_300,
            "{}",
            t.grid.style_table_len()
        );
        t.grid.check_invariants().unwrap();
        let c = t.grid.cursor();
        // The cell just written keeps its color through the collections.
        let col = if c.pending_wrap { c.col } else { c.col - 1 };
        let cell = t.grid.cell(c.row, col);
        assert_eq!(
            t.grid.style(cell.style).fg,
            Color::Rgb(last.0, last.1, last.2)
        );
    }

    #[test]
    fn cluster_table_is_garbage_collected() {
        let mut t = Terminal::new(20, 2);
        t.grid.set_scrollback_limit(0);
        for i in 0..20_000u32 {
            let c = char::from_u32(0x4E00 + (i % 5000)).unwrap();
            // base + combining marks of growing variety: every combination is a new cluster
            let mark = char::from_u32(0x300 + (i % 100)).unwrap();
            t.feed(format!("{c}\u{301}{mark}\r").as_bytes());
        }
        t.grid.check_invariants().unwrap();
        let mut text = String::new();
        for col in 0..20 {
            t.grid.push_cell_text(t.grid.cell(0, col), &mut text);
        }
        assert!(text.contains('\u{301}'));
    }

    #[test]
    fn scrollback_lines_keep_styles_across_gc() {
        let mut t = Terminal::new(10, 2);
        t.grid.set_scrollback_limit(50_000);
        for i in 0..20_000u32 {
            let (r, g) = ((i & 255) as u8, ((i >> 8) & 255) as u8);
            t.feed(format!("\x1b[48;2;{r};{g};1mA\r\n").as_bytes());
        }
        t.grid.check_invariants().unwrap();
        let mut buf = crate::core::scrollback::LineBuf::new();
        assert!(t.grid.scrollback().get_line(0, &mut buf));
        let first = buf.cells[0];
        assert_eq!(t.grid.style(first.style).bg, Color::Rgb(0, 0, 1));
    }

    #[test]
    fn rep_after_wide_and_graphics() {
        let mut t = term(10, 2, "\u{4e2d}\x1b[2b".as_bytes());
        assert_eq!(t.grid.cursor().col, 6);
        t.feed(b"\x1b[H\x1b(0q\x1b[2b");
        let mut s = String::new();
        for col in 0..3 {
            t.grid.push_cell_text(t.grid.cell(0, col), &mut s);
        }
        assert_eq!(s, "\u{2500}\u{2500}\u{2500}");
    }

    fn dec_state(t: &mut Terminal, mode: u16) -> u8 {
        t.grid.pending_responses.clear();
        t.feed(format!("\x1b[?{mode}$p").as_bytes());
        let reply = String::from_utf8(std::mem::take(&mut t.grid.pending_responses)).unwrap();
        let state = reply.trim_end_matches("$y").rsplit(';').next().unwrap();
        state.parse().unwrap()
    }

    #[test]
    fn mouse_pixels_1016_and_the_last_format_set_wins() {
        use crate::core::input::MouseEncoding as Enc;
        let enc = |t: &Terminal| t.grid.modes.input_mouse_encoding();
        let mut t = term(10, 2, b"");
        assert_eq!(enc(&t), Enc::Default);
        t.feed(b"\x1b[?1016h");
        assert_eq!(enc(&t), Enc::SgrPixels);
        assert!(t.grid.modes.mouse_pixels);
        // 1006 after 1016 goes back to cell coordinates; 1016 after 1006 to pixels.
        t.feed(b"\x1b[?1006h");
        assert_eq!(enc(&t), Enc::Sgr);
        t.feed(b"\x1b[?1016h");
        assert_eq!(enc(&t), Enc::SgrPixels);
        // Resetting 1006 while pixels are active changes nothing; resetting 1016 clears them.
        t.feed(b"\x1b[?1006l");
        assert_eq!(enc(&t), Enc::SgrPixels);
        t.feed(b"\x1b[?1016l");
        assert_eq!(enc(&t), Enc::Default);
        assert!(!t.grid.modes.mouse_pixels);
        // 1016 reset when it was never set does not touch the active format.
        t.feed(b"\x1b[?1006h\x1b[?1016l");
        assert_eq!(enc(&t), Enc::Sgr);
        // The other formats replace pixels too.
        t.feed(b"\x1b[?1016h\x1b[?1015h");
        assert_eq!(enc(&t), Enc::Urxvt);
        assert!(!t.grid.modes.mouse_pixels);
        t.feed(b"\x1b[?1016h\x1b[?1005h");
        assert_eq!(enc(&t), Enc::Utf8);
        t.feed(b"\x1b[?1005l");
        assert_eq!(enc(&t), Enc::Default);
        t.feed(b"\x1b[?1015h\x1b[?1015l");
        assert_eq!(enc(&t), Enc::Default);
        t.grid.check_invariants().unwrap();
    }

    #[test]
    fn mouse_pixels_are_independent_of_the_tracking_mode_and_reported_by_decrqm() {
        let mut t = term(10, 2, b"\x1b[?1002h\x1b[?1016h");
        assert_eq!(t.grid.modes.mouse, crate::core::grid::MouseMode::Button);
        assert_eq!(dec_state(&mut t, 1016), 1);
        assert_eq!(dec_state(&mut t, 1006), 2);
        t.feed(b"\x1b[?1006h");
        assert_eq!(dec_state(&mut t, 1016), 2);
        assert_eq!(dec_state(&mut t, 1006), 1);
        t.feed(b"\x1b[?1015h");
        assert_eq!(dec_state(&mut t, 1015), 1);
        assert_eq!(dec_state(&mut t, 1006), 2);
        // RIS goes back to the defaults.
        t.feed(b"\x1b[?1016h\x1bc");
        assert_eq!(dec_state(&mut t, 1016), 2);
        assert!(!t.grid.modes.mouse_pixels);
    }

    #[test]
    fn key_event_mode_9001_is_global_reported_and_reset_by_ris_only() {
        let mut t = term(10, 2, b"");
        assert_eq!(dec_state(&mut t, 9001), 2);
        t.feed(b"\x1b[?9001h");
        assert!(t.grid.modes.win32_input);
        assert_eq!(dec_state(&mut t, 9001), 1);
        // Both screens see the same mode, and DECSTR does not drop it.
        t.feed(b"\x1b[?1049h");
        assert!(t.grid.modes.win32_input);
        t.feed(b"\x1b[?1049l\x1b[!p");
        assert!(t.grid.modes.win32_input);
        t.feed(b"\x1b[?9001l");
        assert_eq!(dec_state(&mut t, 9001), 2);
        t.feed(b"\x1b[?9001h\x1bc");
        assert!(!t.grid.modes.win32_input);
        assert_eq!(dec_state(&mut t, 9001), 2);
    }

    #[test]
    fn hyperlink_table_is_bounded() {
        let mut t = Terminal::new(10, 2);
        for i in 0..6000 {
            t.feed(format!("\x1b]8;;http://x/{i}\x07a").as_bytes());
        }
        assert!(t.grid.links.len() <= 4096);
        t.grid.check_invariants().unwrap();
    }

    fn link_uri(t: &Terminal, row: usize, col: usize) -> Option<String> {
        let id = t.grid.style(t.grid.cell(row, col).style).link;
        t.grid.link(id).map(|l| l.uri.clone())
    }

    #[test]
    fn dead_hyperlinks_are_recycled_and_live_ones_keep_their_targets() {
        // `ls --hyperlink` over a big tree: without recycling, the 4096-entry table filled up
        // for good and no later link worked.
        let mut t = Terminal::new(40, 6);
        t.grid.set_scrollback_limit(50);
        // A visible link at the top of the screen and one saved with DECSC.
        t.feed(b"\x1b[1;1H\x1b]8;;http://visible/\x07V\x1b]8;;\x07");
        t.feed(b"\x1b[2;1H\x1b]8;;http://saved/\x07\x1b7\x1b]8;;\x07");
        let mut collections = 0;
        let mut seen = t.grid.links.len();
        for i in 0..20_000 {
            // Every link is overwritten by the next one (the cell keeps no old target).
            t.feed(format!("\x1b[6;1H\x1b]8;;file:///d/f{i}\x07f{i}\x1b]8;;\x07").as_bytes());
            // The pen's link survives a compaction between its OSC 8 and its text.
            assert_eq!(
                link_uri(&t, 5, 0),
                Some(format!("file:///d/f{i}")),
                "link {i}"
            );
            if t.grid.links.len() < seen {
                collections += 1;
            }
            seen = t.grid.links.len();
        }
        assert!(
            collections >= 5,
            "{collections} compactions in 20 000 links"
        );
        assert!(t.grid.links.len() <= 4096);
        // The visible link is intact and so is the one DECRC brings back.
        assert_eq!(link_uri(&t, 0, 0).as_deref(), Some("http://visible/"));
        t.feed(b"\x1b8\x1b[4;1HS\x1b]8;;\x07");
        assert_eq!(link_uri(&t, 3, 0).as_deref(), Some("http://saved/"));
        // And a new link works at any time.
        t.feed(b"\x1b]8;;http://fresh/\x07F\x1b]8;;\x07");
        assert_eq!(link_uri(&t, 3, 1).as_deref(), Some("http://fresh/"));
        assert!(
            t.grid.links.len() < 3000,
            "{} links kept",
            t.grid.links.len()
        );
        t.grid.check_invariants().unwrap();
    }

    #[test]
    fn an_open_link_survives_compactions_in_the_pen() {
        let mut t = Terminal::new(40, 4);
        t.feed(b"\x1b]8;;http://open/\x07");
        for i in 0..10_000 {
            // Other links come and go through a second pen; DECSC/DECRC keep the open one.
            t.feed(format!("\x1b7\x1b[3;1H\x1b]8;;http://tmp/{i}\x07t\x1b8").as_bytes());
        }
        t.feed(b"\x1b[1;1Hz");
        assert_eq!(link_uri(&t, 0, 0).as_deref(), Some("http://open/"));
        t.grid.check_invariants().unwrap();
    }

    #[test]
    fn a_table_full_of_live_links_does_not_collect_on_every_sequence() {
        // 4096 links all still on screen cannot be recycled; refusing new ones must not cost
        // a full collection per refused link (the backoff keeps it amortized).
        let mut t = Terminal::new(20, 4096);
        for i in 0..4096 {
            t.feed(format!("\x1b[{};1H\x1b]8;;http://live/{i}\x07x\x1b]8;;\x07", i + 1).as_bytes());
        }
        assert_eq!(t.grid.links.len(), 4096);
        let started = std::time::Instant::now();
        for i in 0..5_000 {
            t.feed(format!("\x1b[1;1H\x1b]8;;http://extra/{i}\x07y\x1b]8;;\x07").as_bytes());
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "refused links trigger a collection each: {:?}",
            started.elapsed()
        );
        t.grid.check_invariants().unwrap();
    }

    #[test]
    fn overlong_hyperlink_targets_are_not_links() {
        let mut t = Terminal::new(20, 2);
        let long = "u".repeat(100_000);
        t.feed(format!("\x1b]8;;http://x/{long}\x07a\x1b]8;;\x07").as_bytes());
        assert_eq!(link_uri(&t, 0, 0), None);
        assert!(t.grid.links.is_empty());
        // The text is still printed, and the limit is generous for real URLs.
        assert_eq!(t.grid.cell(0, 0).payload(), 'a' as u32);
        let fine = "u".repeat(4_000);
        t.feed(format!("\x1b]8;;http://x/{fine}\x07b\x1b]8;;\x07").as_bytes());
        assert_eq!(link_uri(&t, 0, 1).map(|u| u.len()), Some(9 + 4_000));
        // A huge `id=` is cut instead of kept whole.
        let id = "i".repeat(10_000);
        t.feed(format!("\x1b]8;id={id};http://y/\x07c\x1b]8;;\x07").as_bytes());
        assert!(t.grid.links.iter().all(|l| l.id.len() <= 256));
    }
}
