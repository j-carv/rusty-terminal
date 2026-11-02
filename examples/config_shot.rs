//! Documentation tool: paints a VT frame file (from `rusty-config --dump-vt`) with Rusty's own
//! GDI renderer into a BMP, without a window and without a pseudo console. The frame goes
//! straight into the terminal core, so the picture shows exactly what Rusty draws for those
//! bytes (the console host of Wine 9 garbles TUI output on its way through ConPTY).
//!
//! Usage: `config_shot <rterm.conf> <frame.vt> <out.bmp> <cols> <rows>` (Windows target only).

#[cfg(windows)]
fn main() {
    if let Err(message) = run() {
        eprintln!("config_shot: {message}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run() -> Result<(), String> {
    use rterm::core::config;
    use rterm::core::vt::Terminal;
    use rterm::platform::render::{encode_bmp24, screen_dpi, Renderer, Surface};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let [conf, frame, out, cols, rows] = args.as_slice() else {
        return Err("usage: config_shot <rterm.conf> <frame.vt> <out.bmp> <cols> <rows>".into());
    };
    let text = std::fs::read_to_string(conf).map_err(|e| format!("{conf}: {e}"))?;
    let (config, _) = config::parse_report(&text);
    let cols: usize = cols.parse().map_err(|_| "bad cols")?;
    let rows: usize = rows.parse().map_err(|_| "bad rows")?;
    let bytes = std::fs::read(frame).map_err(|e| format!("{frame}: {e}"))?;

    let mut terminal = Terminal::new(cols, rows);
    terminal.feed(b"\x1b[?25l");
    terminal.feed(&bytes);
    let mut renderer = Renderer::new(&config, screen_dpi(), Surface::Dib);
    let (width, height) = renderer.client_size_for(cols, rows);
    renderer.resize(width, height);
    renderer.draw_all(&terminal.grid, None);
    let pixels = renderer.pixels().ok_or("no pixel access to the bitmap")?;
    std::fs::write(out, encode_bmp24(width as usize, height as usize, pixels))
        .map_err(|e| format!("{out}: {e}"))
}

#[cfg(not(windows))]
fn main() {
    eprintln!("config_shot only runs on the Windows target (it uses the GDI renderer)");
}
