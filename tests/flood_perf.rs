//! A flood of output through the real path (child -> ConPTY -> reader thread -> bounded queue ->
//! UI thread -> parser -> paint), checked with the run counters `RTERM_PERF_LOG=1` prints when
//! the window closes (`src/platform/perf.rs`): everything arrives, the frame rate stays bounded
//! (the rows are painted once per frame, not once per chunk) and the memory does not grow with
//! the amount of output. Windows only; under Wine it needs the display `scripts/verify.sh` sets
//! up. The whole-size measurements (100 MB, responsiveness, key latency) are in
//! `scripts/bench-flood.sh`.
#![cfg(windows)]

use rterm::sys::{to_wide, user32};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
const MIB: usize = 8;

/// What the window runs: a copy of this test executable. In a normal run of the test suite
/// there is no `flood:` argument and this returns at once.
#[test]
fn __flood_child() {
    let args: Vec<String> = std::env::args().collect();
    let Some(marker) = args.iter().find_map(|a| a.strip_prefix("flood:")) else {
        return;
    };
    let mut console = std::fs::OpenOptions::new()
        .write(true)
        .open("CONOUT$")
        .expect("open the console");
    let line =
        "flood line with some text 0123456789 the quick brown fox jumps over the lazy dog\r\n";
    let chunk = line.repeat(64 * 1024 / line.len());
    let mut sent = 0;
    while sent < MIB << 20 {
        console.write_all(chunk.as_bytes()).expect("write");
        sent += chunk.len();
    }
    std::fs::write(marker, sent.to_string()).expect("marker");
    std::thread::sleep(Duration::from_secs(300));
}

fn field(text: &str, key: &str) -> u64 {
    let pat = format!("{key}=");
    text.lines()
        .filter_map(|l| l.split(&pat).nth(1))
        .filter_map(|rest| rest.split([' ', ',']).next()?.parse().ok())
        .next()
        .unwrap_or_else(|| panic!("no {key} in: {text}"))
}

#[test]
fn a_flood_is_painted_at_a_bounded_rate_and_keeps_the_memory_bounded() {
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return;
    }
    let dir = std::env::temp_dir().join("rterm-flood-perf");
    let _ = std::fs::create_dir_all(&dir);
    let child_exe = dir.join("floodchild.exe");
    std::fs::copy(std::env::current_exe().expect("own path"), &child_exe).expect("copy");
    let marker = dir.join("done.txt");
    let _ = std::fs::remove_file(&marker);
    let config = dir.join("flood.conf");
    std::fs::write(&config, "[cursor]\nblink = false\n").expect("config");

    let window = Command::new(EXE)
        .env("RTERM_PERF_LOG", "1")
        .arg("--config")
        .arg(&config)
        .arg("--cmd")
        .arg(format!(
            "\"{}\" __flood_child flood:{}",
            child_exe.display(),
            marker.display()
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rterm");

    let deadline = Instant::now() + Duration::from_secs(120);
    while !marker.exists() {
        assert!(Instant::now() < deadline, "the flood never ended");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Let the window draw the tail, then close it: the counters are printed on the way out.
    std::thread::sleep(Duration::from_secs(1));
    let class = to_wide("rtermWindow");
    // SAFETY: NUL-terminated UTF-16 class name; a null title matches any.
    let hwnd = unsafe { user32::FindWindowW(class.as_ptr(), std::ptr::null()) };
    assert!(!hwnd.is_null(), "no window");
    // SAFETY: valid window handle; posting a plain message.
    unsafe { user32::PostMessageW(hwnd, user32::WM_CLOSE, 0, 0) };
    let out = window.wait_with_output().expect("wait for rterm");
    let stderr = String::from_utf8_lossy(&out.stderr).replace('\r', "");
    let _ = std::fs::remove_dir_all(&dir);

    // Every byte the child wrote reached the terminal (the console host adds a little).
    let bytes = field(&stderr, "bytes");
    assert!(bytes >= (MIB as u64) << 20, "bytes fed: {bytes}\n{stderr}");
    // A frame at most every ~16 ms while the output flows, whatever the size of the chunks.
    let (feed_ms, paints) = (field(&stderr, "feed_ms").max(1), field(&stderr, "paints"));
    assert!(
        paints * 1000 / feed_ms < 100,
        "{paints} paints in {feed_ms} ms of output\n{stderr}"
    );
    // The queue is bounded and the scrollback is compressed: 8 MiB of text must not show up as
    // memory (the debug build of the window alone is around 40 MB under Wine).
    let peak_kb = field(&stderr, "peak_working_set_kb");
    assert!(peak_kb < 150_000, "peak working set {peak_kb} KB\n{stderr}");
}
