//! Watches the directory of a file for changes, on a thread that sleeps in the kernel
//! (`FindFirstChangeNotificationW`): no polling and no timer. Editors save in several steps
//! (truncate, write, rename), so a change is reported only after the directory has been quiet
//! for [`DEBOUNCE_MS`]. The callback runs on the watcher thread; the window uses it to post a
//! message to itself.

use crate::sys::kernel32::{self as k32, Handle};
use crate::sys::{last_error, to_wide, OwnedHandle};
use std::io;
use std::path::Path;
use std::thread::JoinHandle;

/// Quiet time after the last change before the callback runs.
const DEBOUNCE_MS: u32 = 150;

/// A running watch; dropping it stops the thread.
pub struct Watcher {
    stop: OwnedHandle,
    thread: Option<JoinHandle<()>>,
}

/// What a wait on the change handle and the stop event ended with.
enum Wake {
    Change,
    Quiet,
    Stop,
}

fn wait(change: Handle, stop: Handle, ms: u32) -> Wake {
    let handles = [change, stop];
    // SAFETY: both handles are valid for the whole watch (the caller closes them after the
    // loop) and the array holds the two entries the count says.
    match unsafe { k32::WaitForMultipleObjects(2, handles.as_ptr(), 0, ms) } {
        k32::WAIT_OBJECT_0 => Wake::Change,
        k32::WAIT_TIMEOUT => Wake::Quiet,
        _ => Wake::Stop,
    }
}

fn watch_loop(dir: Vec<u16>, stop: usize, notify: impl Fn()) {
    let filter = k32::FILE_NOTIFY_CHANGE_FILE_NAME
        | k32::FILE_NOTIFY_CHANGE_SIZE
        | k32::FILE_NOTIFY_CHANGE_LAST_WRITE;
    // SAFETY: `dir` is a NUL-terminated UTF-16 path; the result is checked below.
    let change = unsafe { k32::FindFirstChangeNotificationW(dir.as_ptr(), 0, filter) };
    if change == k32::INVALID_HANDLE_VALUE || change.is_null() {
        return;
    }
    let stop = stop as Handle;
    'watching: loop {
        if !matches!(wait(change, stop, k32::INFINITE), Wake::Change) {
            break;
        }
        // Re-arm, then wait for the directory to go quiet; every new change restarts the wait.
        loop {
            // SAFETY: `change` is a live change-notification handle.
            unsafe { k32::FindNextChangeNotification(change) };
            match wait(change, stop, DEBOUNCE_MS) {
                Wake::Change => continue,
                Wake::Quiet => break,
                Wake::Stop => break 'watching,
            }
        }
        notify();
    }
    // SAFETY: `change` is a live change-notification handle, closed once.
    unsafe { k32::FindCloseChangeNotification(change) };
}

impl Watcher {
    /// Starts watching the directory that holds `path`; `notify` runs on the watcher thread
    /// after each burst of changes there (any file, so the callback must check what changed).
    pub fn start(path: &Path, notify: impl Fn() + Send + 'static) -> io::Result<Watcher> {
        let dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => std::env::current_dir()?,
        };
        // Nothing to watch yet: no thread (a thread costs memory for nothing).
        if !dir.is_dir() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let dir = to_wide(&dir.display().to_string());
        // SAFETY: null attributes and name: an unnamed auto-reset-off (manual) event.
        let raw = unsafe { k32::CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if raw.is_null() {
            return Err(last_error());
        }
        // SAFETY: CreateEventW returned a fresh handle that only we own.
        let stop = unsafe { OwnedHandle::from_raw(raw) };
        let stop_raw = stop.as_raw() as usize;
        let thread = std::thread::Builder::new()
            .name("config-watch".into())
            .spawn(move || watch_loop(dir, stop_raw, notify))?;
        Ok(Watcher {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: `stop` is a live event handle; the thread wakes up and ends.
        unsafe { k32::SetEvent(self.stop.as_raw()) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn wait_for(count: &AtomicUsize, at_least: usize) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if count.load(Ordering::SeqCst) >= at_least {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn a_burst_of_writes_is_one_notification_and_dropping_stops_the_thread() {
        let dir = std::env::temp_dir().join(format!("rterm-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the directory");
        let file = dir.join("watched.conf");
        std::fs::write(&file, "a").expect("write");
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let watcher = Watcher::start(&file, move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .expect("start the watcher");
        // Several writes in quick succession: reported once, after the quiet time.
        for i in 0..5 {
            std::fs::write(&file, format!("burst {i}")).expect("write");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(wait_for(&count, 1), "no notification");
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(count.load(Ordering::SeqCst), 1, "the burst was split");
        // A later change is a new notification.
        std::fs::write(&file, "later").expect("write");
        assert!(wait_for(&count, 2), "no second notification");
        let started = Instant::now();
        drop(watcher);
        assert!(started.elapsed() < Duration::from_secs(2), "drop hung");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_directory_is_an_error_and_starts_no_thread() {
        let file = Path::new(r"C:\no\such\directory\rusty.conf");
        assert!(Watcher::start(file, || {}).is_err());
    }
}
