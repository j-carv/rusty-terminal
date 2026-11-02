//! Inline images through the whole terminal core: escape sequences in, placements, cursor
//! movement, replies and scrolling out.

use rterm::core::vt::Terminal;

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

/// A kitty command with a w x h RGB payload.
fn kitty(control: &str, w: usize, h: usize) -> String {
    let data: Vec<u8> = (0..w * h * 3).map(|i| (i * 5) as u8).collect();
    format!("\x1b_G{control},f=24,s={w},v={h};{}\x1b\\", b64(&data))
}

fn term(cols: usize, rows: usize) -> Terminal {
    let mut t = Terminal::new(cols, rows);
    t.grid.set_cell_pixels(8, 16);
    t
}

fn feed(t: &mut Terminal, s: &str) {
    t.feed(s.as_bytes());
    t.grid.check_invariants().unwrap();
}

fn lines(t: &Terminal) -> Vec<u64> {
    let mut v: Vec<u64> = t.grid.gfx.placements().iter().map(|p| p.line).collect();
    v.sort_unstable();
    v
}

fn responses(t: &mut Terminal) -> String {
    String::from_utf8_lossy(&std::mem::take(&mut t.grid.pending_responses)).into_owned()
}

#[test]
fn a_placement_scrolls_with_the_text_and_into_the_scrollback() {
    let mut t = term(20, 6);
    feed(&mut t, "one\r\ntwo\r\n");
    // 8 x 32 pixels: one column, two rows.
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 32));
    assert_eq!(lines(&t), vec![2]);
    assert_eq!(
        (t.grid.cursor().row, t.grid.cursor().col),
        (2, 0),
        "C=1 keeps the cursor"
    );
    for _ in 0..10 {
        feed(&mut t, "x\r\n");
    }
    assert!(t.grid.scrollback().len() > 5);
    assert_eq!(lines(&t), vec![2], "the absolute line does not change");
    // It is in the scrollback: not on the live screen, visible when scrolled back.
    let top = t.grid.screen_top_abs();
    assert!(t.grid.gfx.placements_on(false, top, top + 5).is_empty());
    t.grid.scroll_to_abs_line(2);
    let view = t.grid.view_top_abs();
    assert_eq!(t.grid.gfx.placements_on(false, view, view + 5).len(), 1);
}

#[test]
fn placements_go_when_their_lines_leave_the_scrollback() {
    let mut t = term(20, 4);
    t.grid.set_scrollback_limit(10);
    feed(&mut t, &kitty("a=T", 8, 16));
    assert_eq!(t.grid.gfx.placements().len(), 1);
    for _ in 0..8 {
        feed(&mut t, "x\r\n");
    }
    assert_eq!(t.grid.gfx.placements().len(), 1, "still in the scrollback");
    for _ in 0..30 {
        feed(&mut t, "x\r\n");
    }
    assert!(t.grid.first_abs_line() > 1);
    assert_eq!(t.grid.gfx.placements().len(), 0);
    // The anonymous image went with it.
    assert_eq!(t.grid.gfx.image_count(), 0);
}

#[test]
fn the_cursor_moves_past_the_image() {
    let mut t = term(40, 10);
    feed(&mut t, "ab");
    // 24 x 40 px = 3 columns, 3 rows (40/16 rounds up).
    feed(&mut t, &kitty("a=T,i=1", 24, 40));
    let c = t.grid.cursor();
    assert_eq!((c.row, c.col), (2, 5), "down rows-1, right cols");
    feed(&mut t, "Z");
    assert_eq!(t.grid.cell(2, 5).payload(), u32::from('Z'));
}

#[test]
fn an_image_at_the_bottom_scrolls_the_screen() {
    let mut t = term(40, 5);
    feed(&mut t, "\x1b[5;1H");
    feed(&mut t, &kitty("a=T,i=1", 8, 48)); // three rows
                                            // Placed on the last row, then two lines scrolled so that all three rows are on screen.
    assert_eq!(t.grid.cursor().row, 4);
    let top = t.grid.screen_top_abs();
    let p = &t.grid.gfx.placements()[0];
    assert_eq!(p.line, top + 2);
    assert_eq!(t.grid.scrollback().len(), 2);
}

#[test]
fn an_image_taller_than_the_screen_still_ends_with_the_cursor_on_the_screen() {
    let mut t = term(40, 4);
    feed(&mut t, &kitty("a=T,i=1", 8, 16 * 30));
    let c = t.grid.cursor();
    assert!(c.row < 4);
    t.grid.check_invariants().unwrap();
}

#[test]
fn the_alternate_screen_has_its_own_placements() {
    let mut t = term(20, 6);
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    feed(&mut t, "\x1b[?1049h");
    assert!(t.grid.gfx.placements_on(true, 0, 10).is_empty());
    feed(&mut t, &kitty("a=T,i=2,C=1", 8, 16));
    assert_eq!(t.grid.gfx.placements_on(true, 0, 10).len(), 1);
    assert_eq!(t.grid.gfx.placements().len(), 2);
    feed(&mut t, "\x1b[?1049l");
    assert_eq!(
        t.grid.gfx.placements().len(),
        1,
        "the alternate one is gone"
    );
    assert!(!t.grid.gfx.placements()[0].alt);
    // Entering again starts empty too.
    feed(&mut t, "\x1b[?1049h");
    assert!(t.grid.gfx.placements_on(true, 0, 10).is_empty());
}

#[test]
fn alternate_screen_placements_scroll_with_their_rows() {
    let mut t = term(20, 6);
    feed(&mut t, "\x1b[?1049h\x1b[3;1H");
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    assert_eq!(lines(&t), vec![2]);
    feed(&mut t, "\x1b[1;1H\x1b[M"); // delete line: everything below moves up
    assert_eq!(lines(&t), vec![1]);
    feed(&mut t, "\x1b[1;1H\x1b[L");
    assert_eq!(lines(&t), vec![2]);
    // Scrolling the whole alternate screen by a line.
    feed(&mut t, "\x1b[6;1H\n");
    assert_eq!(lines(&t), vec![1]);
}

#[test]
fn erasing_the_screen_removes_the_images_on_it() {
    let mut t = term(20, 6);
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    feed(&mut t, "\x1b[4;1H");
    feed(&mut t, &kitty("a=T,i=2,C=1", 8, 16));
    assert_eq!(t.grid.gfx.placements().len(), 2);
    // ED 0 at row 4 removes what is below, not the first one.
    feed(&mut t, "\x1b[3;1H\x1b[0J");
    assert_eq!(lines(&t), vec![0]);
    feed(&mut t, "\x1b[2J");
    assert!(t.grid.gfx.placements().is_empty());
}

#[test]
fn ed3_removes_the_images_of_the_scrollback() {
    let mut t = term(20, 4);
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    for _ in 0..10 {
        feed(&mut t, "x\r\n");
    }
    feed(&mut t, &kitty("a=T,i=2,C=1", 8, 16));
    assert_eq!(t.grid.gfx.placements().len(), 2);
    feed(&mut t, "\x1b[3J");
    assert_eq!(t.grid.gfx.placements().len(), 1);
    assert_eq!(t.grid.gfx.placements()[0].image, 2);
}

#[test]
fn partial_erases_keep_the_image() {
    let mut t = term(20, 6);
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    feed(&mut t, "\x1b[1;1H\x1b[2K\x1b[K\x1b[1K\x1b[X");
    assert_eq!(t.grid.gfx.placements().len(), 1);
}

#[test]
fn scroll_regions_move_images_inside_them() {
    let mut t = term(20, 8);
    feed(&mut t, "\x1b[2;7r"); // rows 2..7
    feed(&mut t, "\x1b[4;1H");
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    assert_eq!(lines(&t), vec![3]);
    feed(&mut t, "\x1b[7;1H\n"); // scroll the region up
    assert_eq!(lines(&t), vec![2]);
    feed(&mut t, "\x1b[7;1H\n\n");
    assert!(
        t.grid.gfx.placements().is_empty(),
        "scrolled out at the top of the region"
    );
}

#[test]
fn reset_clears_the_screen_but_not_the_history() {
    let mut t = term(20, 4);
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    for _ in 0..8 {
        feed(&mut t, "x\r\n");
    }
    feed(&mut t, &kitty("a=T,i=2,C=1", 8, 16));
    feed(&mut t, "\x1bc");
    assert_eq!(t.grid.gfx.placements().len(), 1);
    assert_eq!(t.grid.gfx.placements()[0].image, 1);
}

#[test]
fn shrinking_the_height_drops_placements_below() {
    let mut t = term(20, 10);
    feed(&mut t, "\x1b[8;1H");
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    feed(&mut t, "\x1b[2;1H");
    feed(&mut t, &kitty("a=T,i=2,C=1", 8, 16));
    t.resize(20, 5);
    t.grid.check_invariants().unwrap();
    let kept: Vec<u32> = t.grid.gfx.placements().iter().map(|p| p.image).collect();
    assert_eq!(kept, vec![2]);
}

#[test]
fn rewrapping_keeps_an_image_on_its_logical_line() {
    let mut t = term(20, 20);
    // A 45-character line (3 rows at 20 columns), then the image on the next line.
    feed(&mut t, &"x".repeat(45));
    feed(&mut t, "\r\n");
    feed(&mut t, &kitty("a=T,i=1,C=1", 8, 16));
    assert_eq!(lines(&t), vec![3]);
    t.resize(10, 20);
    // The same text is now 5 rows; the image sits right below it.
    assert_eq!(lines(&t), vec![5]);
    t.resize(45, 20);
    assert_eq!(lines(&t), vec![1]);
    t.grid.check_invariants().unwrap();
}

#[test]
fn rewrapping_keeps_the_images_in_the_scrollback_too() {
    let mut t = term(20, 4);
    t.grid.set_eager_reflow_rows(8);
    for i in 0..30 {
        feed(&mut t, &format!("{i:02} {}\r\n", "y".repeat(25)));
        if i % 7 == 0 {
            feed(&mut t, &kitty(&format!("a=T,i={},C=1", i + 1), 8, 16));
        }
    }
    let before = t.grid.gfx.placements().len();
    assert_eq!(before, 5);
    t.resize(10, 4);
    while t.grid.reflow_step(4) {}
    t.grid.check_invariants().unwrap();
    assert_eq!(t.grid.gfx.placements().len(), before);
    // Each image still sits on the row below its own text: the row above starts the
    // (rewrapped) text of its number.
    let mut buf = rterm::core::scrollback::LineBuf::new();
    for p in t.grid.gfx.placements() {
        let abs = p.line;
        let end = t.grid.screen_top_abs();
        let text = if abs < end {
            assert!(t.grid.scrollback().get_abs(abs, &mut buf));
            buf.cells
                .iter()
                .take(2)
                .map(|c| char::from_u32(c.payload()).unwrap())
                .collect::<String>()
        } else {
            (0..2)
                .map(|c| char::from_u32(t.grid.cell((abs - end) as usize, c).payload()).unwrap())
                .collect()
        };
        // The line holding the image is the one after the end of its text, that is the line
        // the cursor was on when it was placed: blank, or the next number once printed.
        let n: u32 = p.image - 1;
        let want = format!("{:02}", n + 1);
        assert_eq!(text, want, "image {}", p.image);
    }
}

#[test]
fn replies_report_the_capabilities() {
    let mut t = term(80, 24);
    t.grid.set_cell_pixels(9, 19);
    feed(&mut t, "\x1b[c");
    assert_eq!(responses(&mut t), "\x1b[?62;4;22c");
    feed(&mut t, "\x1b[14t\x1b[16t\x1b[15t\x1b[18t");
    assert_eq!(
        responses(&mut t),
        "\x1b[4;456;720t\x1b[6;19;9t\x1b[5;456;720t\x1b[8;24;80t"
    );
    feed(&mut t, "\x1b[?1;1;0S\x1b[?2;1;0S\x1b[?3;1;0S");
    assert_eq!(
        responses(&mut t),
        "\x1b[?1;0;256S\x1b[?2;0;8192;8192S\x1b[?3;1S"
    );
    t.grid.gfx.set_enabled(false);
    feed(&mut t, "\x1b[c\x1b[?1;1;0S");
    assert_eq!(responses(&mut t), "\x1b[?62;22c");
}

#[test]
fn kitty_replies_are_written_back() {
    let mut t = term(80, 24);
    feed(&mut t, "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
    assert_eq!(responses(&mut t), "\x1b_Gi=31;OK\x1b\\");
    feed(&mut t, &kitty("a=T,i=5,q=1", 8, 16));
    assert_eq!(responses(&mut t), "");
    feed(&mut t, "\x1b_Ga=p,i=77\x1b\\");
    assert!(responses(&mut t).contains("ENOENT"));
}

#[test]
fn sixel_through_the_parser() {
    let mut t = term(40, 10);
    feed(&mut t, "ab");
    feed(&mut t, "\x1bPq\"1;1;4;12#1;2;100;0;0#1~~~~-#1!4~\x1b\\");
    let p = &t.grid.gfx.placements()[0];
    assert_eq!((p.line, p.col), (0, 2));
    assert_eq!((p.width, p.height, p.rows), (4, 12, 1));
    let c = t.grid.cursor();
    assert_eq!((c.row, c.col), (1, 0), "the line after the image, column 0");
    feed(&mut t, "Q");
    assert_eq!(t.grid.cell(1, 0).payload(), u32::from('Q'));
    // The same bytes with the 8-bit introducers and ST in UTF-8.
    let mut u = term(40, 10);
    u.feed("\u{90}q#1;2;0;100;0#1~~\u{9c}".as_bytes());
    assert_eq!(u.grid.gfx.placements().len(), 1);
}

#[test]
fn other_dcs_strings_and_other_apcs_are_ignored() {
    let mut t = term(40, 10);
    feed(
        &mut t,
        "\x1bP$qm\x1b\\\x1b_Xhello\x1b\\\x1b^pm\x1b\\\x1bXsos\x1b\\ok",
    );
    assert!(t.grid.gfx.placements().is_empty());
    assert_eq!(t.grid.cell(0, 0).payload(), u32::from('o'));
}

#[test]
fn an_interrupted_string_does_nothing() {
    let mut t = term(40, 10);
    // CAN ends the APC without running it.
    let cmd = kitty("a=T,i=1", 4, 4);
    let cut = &cmd[..cmd.len() - 6];
    feed(&mut t, &format!("{cut}\x18tail"));
    assert!(t.grid.gfx.placements().is_empty());
    assert_eq!(t.grid.cell(0, 0).payload(), u32::from('t'));
}

#[test]
fn feeding_in_pieces_gives_the_same_result() {
    let script = format!(
        "hello\r\n{}world\r\n\x1bPq#1;2;100;0;0#1~~~~~~\x1b\\{}\x1b[?1049h{}\x1b[?1049lend",
        kitty("a=T,i=1,m=1", 6, 6).replace("\x1b\\", "\x1b\\\x1b_Gm=0;AAAA\x1b\\"),
        kitty("a=T,i=2,c=3,r=2", 5, 5),
        kitty("a=T,i=3", 4, 4)
    );
    let mut whole = term(30, 12);
    feed(&mut whole, &script);
    for size in [1usize, 2, 3, 7, 16] {
        let mut t = term(30, 12);
        for chunk in script.as_bytes().chunks(size) {
            t.feed(chunk);
        }
        t.grid.check_invariants().unwrap();
        assert_eq!(lines(&t), lines(&whole), "chunks of {size}");
        assert_eq!(t.grid.gfx.image_count(), whole.grid.gfx.image_count());
        assert_eq!(t.grid.cursor().row, whole.grid.cursor().row);
        assert_eq!(t.grid.cursor().col, whole.grid.cursor().col);
    }
}

#[test]
fn memory_stays_inside_the_budget_under_a_flood() {
    let mut t = term(80, 24);
    t.grid.gfx.set_memory_mb(2);
    for i in 0..60u32 {
        feed(&mut t, &kitty(&format!("a=T,i={},C=1", i + 1), 200, 100));
        assert!(t.grid.gfx.memory_used() <= 2 << 20);
    }
    assert!(t.grid.gfx.image_count() < 60);
    assert!(t.grid.gfx.image_count() >= 20);
}

#[test]
fn hostile_bytes_never_break_the_grid() {
    let mut x = 0x1234_5678u32;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let starts: [&[u8]; 6] = [
        b"\x1b_G",
        b"\x1bPq",
        b"\x90",
        b"\x9f",
        b"\x1b_Ga=T,f=32,s=3,v=3;",
        b"\x1bP1;1;1q",
    ];
    for round in 0..150 {
        let mut t = term(1 + (round % 40), 1 + (round % 9));
        t.grid.gfx.set_memory_mb(1);
        let mut bytes: Vec<u8> = Vec::new();
        for _ in 0..40 {
            bytes.extend_from_slice(starts[(next() % 6) as usize]);
            for _ in 0..(next() % 60) {
                let b = match next() % 5 {
                    0 => b"0123456789;,=-"[(next() % 14) as usize],
                    1 => (b'?' + (next() % 64) as u8).min(b'~'),
                    2 => b"ABCDEFGH+/=aip"[(next() % 14) as usize],
                    3 => b"\x1b\\\x18\x1a\r\n\x07"[(next() % 7) as usize],
                    _ => next() as u8,
                };
                bytes.push(b);
            }
            if next() % 3 == 0 {
                bytes.extend_from_slice(b"\x1b\\");
            }
            if next() % 7 == 0 {
                let w = 1 + next() % 40;
                let h = 1 + next() % 12;
                t.resize(w as usize, h as usize);
            }
            t.feed(&bytes);
            bytes.clear();
            t.grid.check_invariants().unwrap();
        }
    }
}

#[test]
fn a_fresh_terminal_holds_no_image_memory() {
    let t = term(80, 24);
    assert_eq!(t.grid.gfx.memory_used(), 0);
    assert_eq!(t.grid.gfx.image_count(), 0);
    assert_eq!(t.grid.gfx.placements().len(), 0);
}

#[test]
fn disabled_graphics_ignore_kitty_and_sixel_and_hide_the_capability() {
    let mut t = term(80, 24);
    t.grid.set_graphics(false, 32);
    feed(&mut t, &kitty("a=T,i=5", 8, 16));
    feed(&mut t, "\x1bPq#1;2;100;0;0#1~~~~\x1b\\");
    feed(&mut t, "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
    feed(&mut t, "\x1b[?1;1;0S");
    assert!(!t.grid.gfx.has_placements());
    assert_eq!(t.grid.gfx.image_count(), 0);
    assert_eq!(t.grid.gfx.memory_used(), 0);
    // Nothing is answered: no kitty reply, no XTSMGRAPHICS reply, DA1 without sixel.
    feed(&mut t, "\x1b[c");
    assert_eq!(responses(&mut t), "\x1b[?62;22c");
    // Turned back on, the same commands work again.
    t.grid.set_graphics(true, 32);
    feed(&mut t, &kitty("a=T,i=5", 8, 16));
    assert!(t.grid.gfx.has_placements());
    feed(&mut t, "\x1b[c");
    assert!(responses(&mut t).ends_with("\x1b[?62;4;22c"));
}

#[test]
fn the_configured_memory_is_the_budget() {
    let mut t = term(80, 24);
    t.grid.set_graphics(true, 4);
    assert_eq!(t.grid.gfx.memory_budget(), 4 << 20);
    t.grid.set_graphics(true, 256);
    assert_eq!(t.grid.gfx.memory_budget(), 256 << 20);
}
