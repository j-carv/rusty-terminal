//! Crash log: a panic hook for the GUI binary. With `panic = "abort"` in release a panic would
//! otherwise end the process without a trace (and with the "has stopped working" box of the
//! system), taking every tab with it. The hook appends a short entry (time, version, thread,
//! message, location, arguments) to `%LOCALAPPDATA%\Rusty\crash.log`, shows one message box with
//! the log path (unless `RTERM_NO_DIALOG` is set or the mode has no window), and ends the process
//! with status 101.
//!
//! Only the interactive window and `--measure-ram` install it; `--headless` and `--screenshot`
//! keep the default behavior (message on stderr), and so do the tests. `RTERM_TEST_PANIC=1` makes
//! a thread panic half a second after start-up (used by `tests/crash_log.rs`).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The log is rotated to `crash.log.old` (one generation) once it passes this size.
const MAX_LOG_BYTES: u64 = 256 * 1024;
/// Exit status after a panic (the one the default hook's tests use for a failed `main`).
pub const EXIT_PANIC: i32 = 101;

static DIALOG: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);

/// `%LOCALAPPDATA%\Rusty\crash.log`, if `LOCALAPPDATA` is set.
pub fn log_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("Rusty").join("crash.log"))
}

/// Installs the hook. `dialog`: show the message box after logging (still off when
/// `RTERM_NO_DIALOG` is set).
pub fn install(dialog: bool) {
    DIALOG.store(
        dialog && std::env::var_os("RTERM_NO_DIALOG").is_none(),
        Ordering::Relaxed,
    );
    std::panic::set_hook(Box::new(|info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("(no message)");
        let location = info.location().map(|l| (l.file(), l.line()));
        let thread = std::thread::current();
        report(thread.name().unwrap_or("<unnamed>"), message, location);
    }));
}

/// `RTERM_TEST_PANIC=1`: panics on a helper thread shortly after start-up.
pub fn arm_test_panic() {
    if std::env::var_os("RTERM_TEST_PANIC").is_none() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("test-panic".into())
        .spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            panic!("RTERM_TEST_PANIC");
        });
}

fn report(thread: &str, message: &str, location: Option<(&str, u32)>) -> ! {
    // A panic inside the hook (or on another thread meanwhile) must not recurse or write twice.
    if !BUSY.swap(true, Ordering::SeqCst) {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let entry = entry(
            crate::sys::diag::local_time(),
            thread,
            message,
            location,
            &args.join(" "),
        );
        let path = log_path();
        if let Some(path) = &path {
            let _ = append(path, &entry);
        }
        let _ = std::io::stderr().write_all(entry.as_bytes());
        if DIALOG.load(Ordering::Relaxed) {
            let mut text = String::from("Rusty hit an internal error and has to close.");
            if let Some(path) = &path {
                text.push_str("\n\nDetails were saved to:\n");
                text.push_str(&path.to_string_lossy());
            }
            crate::sys::diag::error_box(&text, "Rusty");
        }
    }
    std::process::exit(EXIT_PANIC);
}

/// One log entry (ASCII headers, the message as is).
fn entry(
    time: [u16; 6],
    thread: &str,
    message: &str,
    location: Option<(&str, u32)>,
    args: &str,
) -> String {
    let [y, mo, d, h, mi, s] = time;
    let mut e = format!(
        "=== {y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} rterm {} ===\n",
        env!("CARGO_PKG_VERSION")
    );
    e.push_str("thread: ");
    e.push_str(thread);
    e.push_str("\npanic: ");
    e.push_str(message);
    if let Some((file, line)) = location {
        e.push_str("\nat: ");
        e.push_str(file);
        e.push(':');
        e.push_str(&line.to_string());
    }
    e.push_str("\nargs: ");
    e.push_str(args);
    e.push_str("\n\n");
    e
}

/// Appends `entry` to the log, creating the folder and rotating an oversized file first.
fn append(path: &Path, entry: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        // Only `%LOCALAPPDATA%\Rusty` is ever missing (LOCALAPPDATA itself exists).
        let _ = fs::create_dir(dir);
    }
    rotate(path);
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(entry.as_bytes())
}

fn rotate(path: &Path) {
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        // Windows `rename` replaces an existing `crash.log.old`.
        let _ = fs::rename(path, path.with_extension("log.old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rterm-crash-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn entry_has_time_version_thread_message_location_and_args() {
        let e = entry(
            [2026, 11, 2, 9, 5, 7],
            "main",
            "boom",
            Some(("src/a.rs", 12)),
            "--cmd x",
        );
        assert!(e.starts_with("=== 2026-11-02 09:05:07 rterm "), "{e}");
        assert!(e.contains(env!("CARGO_PKG_VERSION")));
        assert!(e.contains("\nthread: main\npanic: boom\nat: src/a.rs:12\nargs: --cmd x\n\n"));
        assert!(!entry([0; 6], "t", "m", None, "").contains("\nat:"));
    }

    #[test]
    fn append_creates_the_folder_and_keeps_adding() {
        let base = scratch("append");
        fs::create_dir_all(&base).unwrap();
        let path = base.join("Rusty").join("crash.log");
        append(&path, "one\n").unwrap();
        append(&path, "two\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntwo\n");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn an_oversized_log_rotates_to_one_old_file() {
        let path = scratch("rotate").join("crash.log");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize + 1]).unwrap();
        fs::write(path.with_extension("log.old"), "older").unwrap();
        append(&path, "fresh\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "fresh\n");
        assert_eq!(
            fs::metadata(path.with_extension("log.old")).unwrap().len(),
            MAX_LOG_BYTES + 1
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_small_log_does_not_rotate() {
        let path = scratch("small").join("crash.log");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        append(&path, "a\n").unwrap();
        append(&path, "b\n").unwrap();
        assert!(!path.with_extension("log.old").exists());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
