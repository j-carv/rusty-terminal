//! A cell buffer to draw on and a presenter that turns the difference between two frames into
//! VT output: cursor moves, truecolor SGR, only for the cells that changed, wrapped in
//! synchronized output so the terminal never shows a half-drawn frame.

use super::logo_image;
use rterm::core::chrome::palette::blend;
use rterm::core::config::Rgb;
use rterm::core::width::char_width;
use std::fmt::Write as _;

pub const BOLD: u8 = 1;
pub const DIM: u8 = 2;
pub const ITALIC: u8 = 4;
pub const UNDERLINE: u8 = 8;

/// One screen cell. `'\0'` marks the right half of a double-width character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Rgb,
    pub bg: Rgb,
    pub attrs: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub fn new(x: usize, y: usize, w: usize, h: usize) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, col: usize, row: usize) -> bool {
        col >= self.x && col < self.x + self.w && row >= self.y && row < self.y + self.h
    }

    /// Shrinks by `dx` columns and `dy` rows on every side.
    pub fn inset(&self, dx: usize, dy: usize) -> Rect {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w.saturating_sub(2 * dx),
            h: self.h.saturating_sub(2 * dy),
        }
    }

    pub fn right(&self) -> usize {
        self.x + self.w
    }

    pub fn bottom(&self) -> usize {
        self.y + self.h
    }
}

/// Foreground, optional background (`None` keeps what is already there) and attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub fg: Rgb,
    pub bg: Option<Rgb>,
    pub attrs: u8,
}

impl Style {
    pub fn new(fg: Rgb) -> Style {
        Style {
            fg,
            bg: None,
            attrs: 0,
        }
    }

    pub fn on(mut self, bg: Rgb) -> Style {
        self.bg = Some(bg);
        self
    }

    pub fn bold(mut self) -> Style {
        self.attrs |= BOLD;
        self
    }

    pub fn italic(mut self) -> Style {
        self.attrs |= ITALIC;
        self
    }

    #[cfg(test)]
    pub fn underline(mut self) -> Style {
        self.attrs |= UNDERLINE;
        self
    }
}

/// The frame being drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffer {
    pub w: usize,
    pub h: usize,
    cells: Vec<Cell>,
    /// Cells the wordmark picture covers, when the terminal draws pictures. The cells under it
    /// stay blank: the picture is drawn over them by the terminal, not by the presenter.
    pub picture: Option<Rect>,
}

impl Buffer {
    pub fn new(w: usize, h: usize, bg: Rgb) -> Buffer {
        let blank = Cell {
            ch: ' ',
            fg: bg,
            bg,
            attrs: 0,
        };
        Buffer {
            w,
            h,
            cells: vec![blank; w * h],
            picture: None,
        }
    }

    pub fn cell(&self, x: usize, y: usize) -> Cell {
        self.cells[y * self.w + x]
    }

    /// The text of a row, for tests and diagnostics (continuation cells are skipped).
    pub fn row_text(&self, y: usize) -> String {
        (0..self.w)
            .map(|x| self.cell(x, y).ch)
            .filter(|&c| c != '\0')
            .collect()
    }

    fn put(&mut self, x: usize, y: usize, ch: char, style: Style) {
        let old = self.cell(x, y);
        // Overwriting half of a wide character leaves no orphan half behind.
        if old.ch == '\0' && x > 0 {
            self.cells[y * self.w + x - 1].ch = ' ';
        }
        if x + 1 < self.w && self.cell(x + 1, y).ch == '\0' && char_width(old.ch) == 2 {
            self.cells[y * self.w + x + 1].ch = ' ';
        }
        self.cells[y * self.w + x] = Cell {
            ch,
            fg: style.fg,
            bg: style.bg.unwrap_or(old.bg),
            attrs: style.attrs,
        };
    }

    /// Draws one character if the position is on screen.
    pub fn set(&mut self, x: usize, y: usize, ch: char, style: Style) {
        if x < self.w && y < self.h {
            self.put(x, y, ch, style);
        }
    }

    /// Draws `text` at (`x`, `y`) clipped to `clip`. Returns the columns used.
    pub fn text_in(&mut self, clip: Rect, x: usize, y: usize, text: &str, style: Style) -> usize {
        if y < clip.y || y >= clip.bottom() || y >= self.h {
            return 0;
        }
        let limit = clip.right().min(self.w);
        let mut cx = x;
        for ch in text.chars() {
            let width = usize::from(char_width(ch));
            if width == 0 {
                continue;
            }
            if cx < clip.x {
                cx += width;
                continue;
            }
            if cx + width > limit {
                break;
            }
            self.put(cx, y, ch, style);
            if width == 2 {
                self.put(cx + 1, y, '\0', style);
            }
            cx += width;
        }
        cx.saturating_sub(x)
    }

    /// Draws `text` clipped to the whole buffer.
    pub fn text(&mut self, x: usize, y: usize, text: &str, style: Style) -> usize {
        let all = Rect::new(0, 0, self.w, self.h);
        self.text_in(all, x, y, text, style)
    }

    /// Fills a rectangle with spaces on `bg`.
    pub fn fill(&mut self, r: Rect, bg: Rgb) {
        for y in r.y..r.bottom().min(self.h) {
            for x in r.x..r.right().min(self.w) {
                self.cells[y * self.w + x] = Cell {
                    ch: ' ',
                    fg: bg,
                    bg,
                    attrs: 0,
                };
            }
        }
    }

    /// Changes the background of a rectangle and keeps the text.
    pub fn tint(&mut self, r: Rect, bg: Rgb) {
        for y in r.y..r.bottom().min(self.h) {
            for x in r.x..r.right().min(self.w) {
                self.cells[y * self.w + x].bg = bg;
            }
        }
    }

    pub fn hline(&mut self, x: usize, y: usize, len: usize, ch: char, style: Style) {
        for i in 0..len {
            self.set(x + i, y, ch, style);
        }
    }

    /// A rounded box: `fill` inside, `border` colour for the outline.
    pub fn rounded_box(&mut self, r: Rect, border: Rgb, fill: Rgb) {
        if r.w < 2 || r.h < 2 {
            return;
        }
        self.fill(r, fill);
        let line = Style::new(border).on(fill);
        self.hline(r.x + 1, r.y, r.w - 2, '─', line);
        self.hline(r.x + 1, r.bottom() - 1, r.w - 2, '─', line);
        for y in r.y + 1..r.bottom() - 1 {
            self.set(r.x, y, '│', line);
            self.set(r.right() - 1, y, '│', line);
        }
        self.set(r.x, r.y, '╭', line);
        self.set(r.right() - 1, r.y, '╮', line);
        self.set(r.x, r.bottom() - 1, '╰', line);
        self.set(r.right() - 1, r.bottom() - 1, '╯', line);
    }

    /// Pulls every colour towards `toward` (`alpha` of 255): the dimmed backdrop of a dialog.
    pub fn dim(&mut self, toward: Rgb, alpha: u8) {
        for cell in &mut self.cells {
            cell.fg = blend(toward, cell.fg, alpha);
            cell.bg = blend(toward, cell.bg, alpha);
        }
    }
}

/// Remembers the last frame and writes only what changed.
#[derive(Default)]
pub struct Presenter {
    prev: Option<Buffer>,
    /// The picture as the terminal shows it now.
    shown: Option<Rect>,
    /// The picture was sent; the terminal keeps it for the rest of the session.
    sent: bool,
}

type Sgr = (Rgb, Rgb, u8);

impl Presenter {
    pub fn new() -> Presenter {
        Presenter::default()
    }

    /// Forgets the last frame: the next one repaints everything.
    pub fn invalidate(&mut self) {
        self.prev = None;
    }

    /// The VT bytes that bring the screen from the previous frame to `frame` (empty when
    /// nothing changed).
    pub fn render(&mut self, frame: &Buffer) -> Vec<u8> {
        let mut out = String::new();
        let prev = self
            .prev
            .take()
            .filter(|p| p.w == frame.w && p.h == frame.h);
        let full = prev.is_none();
        let mut sgr: Option<Sgr> = None;
        for y in 0..frame.h {
            let changed: Vec<bool> = (0..frame.w)
                .map(|x| {
                    prev.as_ref()
                        .is_none_or(|p| p.cell(x, y) != frame.cell(x, y))
                })
                .collect();
            let mut x = 0;
            while x < frame.w {
                if !changed[x] {
                    x += 1;
                    continue;
                }
                x = write_run(&mut out, frame, &changed, x, y, &mut sgr);
            }
        }
        let picture = self.picture(frame.picture, full);
        self.prev = Some(frame.clone());
        if out.is_empty() && picture.is_empty() {
            return Vec::new();
        }
        format!("\x1b[?2026h{out}{picture}\x1b[0m\x1b[?2026l").into_bytes()
    }

    /// The picture commands that bring the terminal from the picture shown to `want`. After a
    /// full repaint every picture comes off the screen first (the screen may have been cleared
    /// or resized under it).
    fn picture(&mut self, want: Option<Rect>, full: bool) -> String {
        let mut out = String::new();
        if full && self.shown.is_some() {
            out.push_str(logo_image::REMOVE_ALL);
            self.shown = None;
        }
        if want == self.shown {
            return out;
        }
        if self.shown.is_some() {
            out.push_str(&logo_image::remove());
        }
        if let Some(area) = want {
            if !self.sent {
                out.push_str(&logo_image::transmit());
                self.sent = true;
            }
            out.push_str(&logo_image::place(area));
        }
        self.shown = want;
        out
    }
}

/// Writes the run of changed cells that starts at `x` (bridging gaps of up to three unchanged
/// cells, cheaper than a cursor move). Returns the column after the run.
fn write_run(
    out: &mut String,
    frame: &Buffer,
    changed: &[bool],
    x: usize,
    y: usize,
    sgr: &mut Option<Sgr>,
) -> usize {
    let start = if frame.cell(x, y).ch == '\0' && x > 0 {
        x - 1
    } else {
        x
    };
    let mut last = x;
    let mut scan = x;
    while scan < frame.w && scan <= last + 3 {
        if changed[scan] {
            last = scan;
        }
        scan += 1;
    }
    let end = (last + 1).min(frame.w);
    let _ = write!(out, "\x1b[{};{}H", y + 1, start + 1);
    for cx in start..end {
        let cell = frame.cell(cx, y);
        if cell.ch != '\0' {
            set_sgr(out, sgr, &cell);
            out.push(cell.ch);
        }
    }
    end
}

/// Brings the terminal to the colours and attributes of `cell`. One parameter group per
/// sequence (`38;2;r;g;b` and `48;2;r;g;b` separately): the simplest form, which even the
/// weakest console parsers read correctly.
fn set_sgr(out: &mut String, current: &mut Option<Sgr>, cell: &Cell) {
    let want = (cell.fg, cell.bg, cell.attrs);
    let (mut send_fg, mut send_bg) = (true, true);
    match *current {
        Some(have) if have == want => return,
        Some((fg, bg, attrs)) if attrs == cell.attrs => {
            send_fg = fg != cell.fg;
            send_bg = bg != cell.bg;
        }
        _ => {
            out.push_str("\x1b[0m");
            for (flag, code) in [(BOLD, 1), (DIM, 2), (ITALIC, 3), (UNDERLINE, 4)] {
                if cell.attrs & flag != 0 {
                    let _ = write!(out, "\x1b[{code}m");
                }
            }
        }
    }
    if send_fg {
        let c = cell.fg;
        let _ = write!(out, "\x1b[38;2;{};{};{}m", c.r, c.g, c.b);
    }
    if send_bg {
        let c = cell.bg;
        let _ = write!(out, "\x1b[48;2;{};{};{}m", c.r, c.g, c.b);
    }
    *current = Some(want);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rterm::core::vt::Terminal;

    const BG: Rgb = Rgb::new(10, 10, 10);
    const FG: Rgb = Rgb::new(200, 200, 200);
    const RED: Rgb = Rgb::new(220, 40, 40);

    fn screen_of(bytes: &[u8], w: usize, h: usize) -> Terminal {
        let mut t = Terminal::new(w, h);
        t.feed(bytes);
        t
    }

    /// Same text and attributes (the cursor position is not screen content).
    fn assert_same_screen(a: &Terminal, b: &Terminal) {
        let body = |t: &Terminal| {
            let snapshot = t.grid.snapshot();
            let at = snapshot.find("--- text").unwrap();
            snapshot[at..].to_string()
        };
        assert_eq!(body(a), body(b));
    }

    #[test]
    fn text_is_clipped_and_wide_characters_take_two_cells() {
        let mut buf = Buffer::new(6, 2, BG);
        let style = Style::new(FG);
        assert_eq!(buf.text(1, 0, "abcdefgh", style), 5);
        assert_eq!(buf.row_text(0), " abcde");
        assert_eq!(buf.text(0, 1, "中a", style), 3);
        assert_eq!(buf.cell(1, 1).ch, '\0');
        // A wide character that does not fit is dropped, not split.
        assert_eq!(buf.text(5, 1, "中", style), 0);
        assert_eq!(buf.text(0, 5, "off screen", style), 0);
    }

    #[test]
    fn overwriting_half_of_a_wide_character_clears_the_other_half() {
        let mut buf = Buffer::new(4, 1, BG);
        buf.text(0, 0, "中", Style::new(FG));
        buf.set(1, 0, 'x', Style::new(FG));
        assert_eq!(buf.row_text(0), " x  ");
    }

    #[test]
    fn style_without_background_keeps_the_cell_background() {
        let mut buf = Buffer::new(4, 1, BG);
        buf.fill(Rect::new(0, 0, 4, 1), Rgb::new(1, 2, 3));
        buf.text(0, 0, "ab", Style::new(FG));
        assert_eq!(buf.cell(0, 0).bg, Rgb::new(1, 2, 3));
        buf.text(2, 0, "c", Style::new(FG).on(RED));
        assert_eq!(buf.cell(2, 0).bg, RED);
    }

    #[test]
    fn rounded_box_draws_corners_and_fills_inside() {
        let mut buf = Buffer::new(5, 3, BG);
        buf.rounded_box(Rect::new(0, 0, 5, 3), RED, FG);
        assert_eq!(buf.row_text(0), "╭───╮");
        assert_eq!(buf.row_text(1), "│   │");
        assert_eq!(buf.row_text(2), "╰───╯");
        assert_eq!(buf.cell(2, 1).bg, FG);
    }

    #[test]
    fn first_frame_paints_everything_and_an_identical_frame_paints_nothing() {
        let mut presenter = Presenter::new();
        let mut buf = Buffer::new(8, 2, BG);
        buf.text(0, 0, "olá", Style::new(FG).bold());
        let first = presenter.render(&buf);
        assert!(first.starts_with(b"\x1b[?2026h") && first.ends_with(b"\x1b[?2026l"));
        let t = screen_of(&first, 8, 2);
        let snapshot = t.grid.snapshot();
        let first_row = snapshot.lines().skip_while(|l| *l != "--- text").nth(1);
        assert_eq!(first_row, Some("olá"));
        assert!(presenter.render(&buf).is_empty());
    }

    #[test]
    fn diff_frames_reach_the_same_screen_as_a_fresh_paint() {
        let mut presenter = Presenter::new();
        let mut a = Buffer::new(20, 4, BG);
        a.text(0, 0, "primeiro quadro", Style::new(FG));
        a.text(3, 2, "中文 wide", Style::new(RED).bold().on(FG));
        let mut b = a.clone();
        b.text(0, 0, "segundo", Style::new(RED));
        b.text(10, 3, "x", Style::new(FG).underline());
        b.fill(Rect::new(0, 2, 20, 1), BG);
        b.text(5, 2, "中", Style::new(FG).italic());
        let mut screen = Terminal::new(20, 4);
        screen.feed(&presenter.render(&a));
        let delta = presenter.render(&b);
        screen.feed(&delta);
        let fresh = screen_of(&Presenter::new().render(&b), 20, 4);
        assert_same_screen(&screen, &fresh);
        assert_eq!(screen.grid.check_invariants(), Ok(()));
    }

    #[test]
    fn resize_repaints_and_invalidate_forces_a_full_paint() {
        let mut presenter = Presenter::new();
        let mut buf = Buffer::new(6, 2, BG);
        buf.text(0, 0, "abc", Style::new(FG));
        presenter.render(&buf);
        let bigger = Buffer::new(7, 3, BG);
        assert!(!presenter.render(&bigger).is_empty());
        assert!(presenter.render(&bigger).is_empty());
        presenter.invalidate();
        assert!(!presenter.render(&bigger).is_empty());
    }

    #[test]
    fn unchanged_cells_are_not_rewritten() {
        let mut presenter = Presenter::new();
        let mut buf = Buffer::new(200, 2, BG);
        buf.text(0, 0, &"x".repeat(200), Style::new(FG));
        let full = presenter.render(&buf).len();
        buf.text(20, 0, "y", Style::new(RED));
        let delta = presenter.render(&buf);
        assert!(delta.len() < full / 2, "{} vs {full}", delta.len());
        assert!(String::from_utf8_lossy(&delta).contains("\x1b[1;21H"));
    }

    #[test]
    fn dimming_blends_towards_the_backdrop_colour() {
        let mut buf = Buffer::new(2, 1, Rgb::new(100, 100, 100));
        buf.dim(Rgb::new(0, 0, 0), 128);
        assert_eq!(buf.cell(0, 0).bg, Rgb::new(50, 50, 50));
    }
}
