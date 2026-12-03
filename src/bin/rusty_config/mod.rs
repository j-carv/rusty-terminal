//! The settings program: the command line, the headless `--script` mode and the console loop.
//! The screens and the state machine are the shared `ui` module (`src/ui/`, also in
//! `rusty_ui.dll`); only `term` talks to the operating system.

mod keymap_win;
mod term;

pub use crate::ui::{app, event, logo_image, screen, script};

#[cfg(test)]
mod tests;

use app::App;
use event::Event;
use rterm::core::config::LogoMode;
use rterm::core::settings::file;
use rterm::core::settings::Store;
use screen::Presenter;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const USAGE: &str = "\
rusty-config: edit the Rusty settings

Usage: rusty-config [options]
  --config <path>    config file (default: $RUSTY_CONFIG, or the Rusty config folder)
  --demo <screen>    open already on a screen: main, theme, themes, color, font, edit,
                     capture, conflict, search, confirm, help, light, shortcuts, profiles, profile
  --script <events>  headless: apply comma-separated events (see script.rs), then exit
  --size <WxH>       terminal size for --script and --dump (default 100x30)
  --dump             with --script: print the final screen as text
  --dump-vt          with --script: print the final frame as VT bytes
  --shown-path <t>   show this text as the file path in the header (screenshots)
  --logo <auto|image|text>  the header wordmark; overrides [graphics] logo in the config
                     (auto: a picture when the terminal draws pictures, see RUSTY_GRAPHICS)
  -h, --help         this text
";

#[derive(Default)]
struct Args {
    config: Option<PathBuf>,
    demo: Option<String>,
    script: Option<String>,
    size: Option<(usize, usize)>,
    dump: bool,
    dump_vt: bool,
    shown_path: Option<String>,
    logo: Option<LogoMode>,
    help: bool,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--config" | "-c" => out.config = Some(PathBuf::from(value("--config")?)),
            "--demo" => out.demo = Some(value("--demo")?),
            "--script" => out.script = Some(value("--script")?),
            "--size" => out.size = Some(parse_size(&value("--size")?)?),
            "--dump" => out.dump = true,
            "--dump-vt" => out.dump_vt = true,
            "--shown-path" => out.shown_path = Some(value("--shown-path")?),
            "--logo" => {
                out.logo = Some(match value("--logo")?.as_str() {
                    "auto" => LogoMode::Auto,
                    "image" => LogoMode::Image,
                    "text" => LogoMode::Text,
                    other => return Err(format!("--logo takes auto, image or text, not {other}")),
                })
            }
            "-h" | "--help" => out.help = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(out)
}

fn parse_size(text: &str) -> Result<(usize, usize), String> {
    let bad = || format!("bad size {text:?}, expected WxH");
    let (w, h) = text.split_once('x').ok_or_else(bad)?;
    Ok((w.parse().map_err(|_| bad())?, h.parse().map_err(|_| bad())?))
}

fn config_path(args: &Args) -> PathBuf {
    args.config
        .clone()
        .or_else(|| std::env::var_os("RUSTY_CONFIG").map(PathBuf::from))
        .unwrap_or_else(file::default_path)
}

/// Runs the program and returns the exit code.
pub fn run(args: &[String]) -> i32 {
    match try_run(args) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("rusty-config: {message}");
            1
        }
    }
}

fn try_run(args: &[String]) -> Result<(), String> {
    let args = parse_args(args)?;
    if args.help {
        print!("{USAGE}");
        return Ok(());
    }
    let path = config_path(&args);
    let text = file::load(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let size = args.size.unwrap_or((100, 30));
    let mut app = App::new(Store::new(&text), path, size);
    app.shown_path = args.shown_path.clone();
    app.logo_flag = args.logo;
    app.resolve_logo();
    let mut events = Vec::new();
    if let Some(name) = &args.demo {
        let demo = script::demo(name).ok_or_else(|| format!("unknown demo screen {name:?}"))?;
        events.extend(script::parse(demo)?);
    }
    if let Some(text) = &args.script {
        events.extend(script::parse(text)?);
        return headless(app, events, &args);
    }
    interactive(app, events).map_err(|e| e.to_string())
}

/// Applies the events without a terminal, then optionally prints the last frame.
fn headless(mut app: App, events: Vec<Event>, args: &Args) -> Result<(), String> {
    for event in events {
        app.handle(event);
        if app.quit {
            break;
        }
    }
    if args.dump || args.dump_vt {
        let frame = app.render();
        if args.dump_vt {
            let bytes = Presenter::new().render(&frame);
            io::Write::write_all(&mut io::stdout(), &bytes).map_err(|e| e.to_string())?;
        } else {
            for y in 0..frame.h {
                println!("{}", frame.row_text(y).trim_end());
            }
        }
    }
    Ok(())
}

/// The event loop: draw, block for input, repeat. Nothing runs while the user is idle, except a
/// one-shot wake-up to take an expired toast down. The terminal is asked whether it draws
/// pictures only when the header needs that answer (auto mode, no `RUSTY_GRAPHICS`), once.
fn interactive(mut app: App, initial: Vec<Event>) -> io::Result<()> {
    let mut session = term::Session::open()?;
    app.size = session.size();
    app.graphics_env = logo_image::from_env(std::env::var("RUSTY_GRAPHICS").ok().as_deref());
    app.resolve_logo();
    for event in initial {
        app.handle(event);
    }
    let mut presenter = Presenter::new();
    loop {
        if app.wants_picture_query() {
            let pictures = session.pictures();
            app.answer_picture_query(pictures);
        }
        let wake = app.tick(Instant::now());
        let frame = app.render();
        let bytes = presenter.render(&frame);
        if !bytes.is_empty() {
            session.write(&bytes)?;
        }
        if app.quit {
            return Ok(());
        }
        if let Some(event) = session.next_event(wake)? {
            handle_burst(&mut app, &mut presenter, &mut session, event)?;
        }
    }
}

/// Handles one event and everything already queued behind it, so a burst of key repeats
/// draws one frame.
fn handle_burst(
    app: &mut App,
    presenter: &mut Presenter,
    session: &mut term::Session,
    first: Event,
) -> io::Result<()> {
    let mut next = Some(first);
    while let Some(event) = next {
        if matches!(event, Event::Resize(..)) {
            presenter.invalidate();
        }
        app.handle(event);
        if app.quit {
            break;
        }
        next = session.next_event(Some(Duration::ZERO))?;
    }
    Ok(())
}
