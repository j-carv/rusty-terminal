//! `--screenshot`: runs the child on a pseudo console, waits for its output to go quiet and
//! renders the final screen through the normal GDI renderer into an off-screen DIB section,
//! then writes it as a 24-bit BMP. No window is created.

use crate::core::config::Config;
use crate::platform::render::{encode_bmp24, screen_dpi, CursorView, Renderer, Surface};
use crate::platform::session::Session;
use std::io;
use std::path::Path;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Output must stay quiet this long for the screen to count as settled.
const IDLE: Duration = Duration::from_millis(500);
/// After the child exits, output is drained until it is quiet this long.
const EXITED_IDLE: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(20);

/// Captures the screen of `cmd` into the BMP file `out`. Gives up waiting after `timeout`
/// (the screen as it is then is still captured). With `RTERM_SCREENSHOT_FEED=<file>` the bytes
/// of that file are fed to the terminal first, as if the program had written them: the way to
/// capture inline images, which a pseudo console does not always pass through.
pub fn run(config: &Config, cmd: &str, out: &Path, timeout: Duration) -> io::Result<()> {
    let (cols, rows) = (config.window.cols as usize, config.window.rows as usize);
    // The renderer comes first: the grid needs the cell size before it sees any output.
    let mut renderer = Renderer::new(config, screen_dpi(), Surface::Dib);
    let (cw, ch) = renderer.cell_size();
    let mut session = Session::spawn(cmd, cols as u16, rows as u16, None)?;
    session.term.grid.set_cell_pixels(cw as u32, ch as u32);
    session
        .term
        .feed(crate::platform::window::default_cursor_sequence(config).as_bytes());
    if let Some(path) = std::env::var_os("RTERM_SCREENSHOT_FEED") {
        session.feed(&std::fs::read(path)?)?;
    }
    wait_until_quiet(&mut session, timeout)?;

    let (width, height) = renderer.client_size_for(cols, rows);
    renderer.resize(width, height);
    let grid = &session.term.grid;
    let cursor = grid.modes.cursor_visible.then(|| {
        let c = grid.cursor();
        CursorView {
            row: c.row,
            col: c.col,
            shape: grid.modes.cursor_shape,
            focused: true,
        }
    });
    renderer.draw_all(grid, cursor);
    let pixels = renderer
        .pixels()
        .ok_or_else(|| io::Error::other("no pixel access to the off-screen bitmap"))?;
    std::fs::write(out, encode_bmp24(width as usize, height as usize, pixels))
}

fn wait_until_quiet(session: &mut Session, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let mut last_output: Option<Instant> = None;
    let mut exited_at: Option<Instant> = None;
    loop {
        match session.pty.output().recv_timeout(POLL) {
            Ok(chunk) => {
                session.feed(&chunk)?;
                last_output = Some(Instant::now());
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        if exited_at.is_none() && session.pty.wait_exit(Duration::ZERO) {
            exited_at = Some(now);
        }
        let quiet = |since: Option<Instant>, span: Duration| {
            since.is_some_and(|t| now.duration_since(t) >= span)
        };
        if quiet(last_output, IDLE) || now >= deadline {
            return Ok(());
        }
        // A finished child with no further output (drained for a moment) is also settled.
        if let Some(t) = exited_at {
            if quiet(last_output.or(Some(t)).map(|l| l.max(t)), EXITED_IDLE) {
                return Ok(());
            }
        }
    }
}
