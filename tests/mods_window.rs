//! The mods in the real window (Windows only; under Wine `scripts/verify.sh` provides the
//! display). Each test writes mods into a temporary `APPDATA`, starts `rterm.exe` with
//! `[mods] enabled` and reads what it logs: `RTERM_MODS_LOG=1` prints one line per request the
//! window carries out, and `mods.log` (in the temporary `LOCALAPPDATA`) has what the host logs.
//!
//! The engine, `rusty-luau.dll`, is built by `scripts/build-luau.sh` into `target/mods`. The
//! window looks for it next to `rterm.exe`, so the tests copy it there. Without the engine (no
//! mingw when it was built) the tests say so and pass.
#![cfg(windows)]

use rterm::sys::user32;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;
#[path = "support/rterm.rs"]
mod rsup;
use rsup::{wait_window, Rterm};

/// The tests find "the" window by class name, so they must not run at the same time.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

const EXE: &str = env!("CARGO_BIN_EXE_rterm");
const ENGINE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/target/mods/rusty-luau.dll");
const IDLE: &str = "ping.exe -n 61 127.0.0.1";

/// A folder for one test: the app data the child sees, its config and its mods.
struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(test: &str) -> Sandbox {
        let root =
            std::env::temp_dir().join(format!("rterm-mods-window-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp folder");
        Sandbox { root }
    }

    /// `APPDATA` of the child: the mods are in `Rusty\mods` under it.
    fn appdata(&self) -> PathBuf {
        self.root.join("appdata")
    }

    /// `LOCALAPPDATA` of the child: `Rusty\mods.log` and the mods' data.
    fn localappdata(&self) -> PathBuf {
        self.root.join("local")
    }

    fn mods_dir(&self) -> PathBuf {
        self.appdata().join("Rusty").join("mods")
    }

    fn mods_log(&self) -> PathBuf {
        self.localappdata().join("Rusty").join("mods.log")
    }

    /// Writes mod `name`: a `mod.ini` with the extra lines, and `init.luau`.
    fn write_mod(&self, name: &str, extra: &str, init: &str) {
        let dir = self.mods_dir().join(name);
        fs::create_dir_all(&dir).expect("mod folder");
        let ini = format!("name = {name}\nversion = 1.0.0\nmain = init.luau\napi = 1\n{extra}");
        fs::write(dir.join("mod.ini"), ini).expect("mod.ini");
        fs::write(dir.join("init.luau"), init).expect("init.luau");
    }

    /// A config file with `[mods] enabled` set to `enabled`.
    fn config(&self, enabled: &str) -> PathBuf {
        let path = self.root.join("rusty.conf");
        fs::write(&path, format!("[mods]\nenabled = \"{enabled}\"\n")).expect("config");
        path
    }

    /// Copies the engine next to `rterm.exe`, where the window looks for it, and checks that the
    /// mods DLL (`rusty_mods.dll`, built into the same profile folder) is there too. False when
    /// something was not built.
    fn engine_next_to_exe(&self) -> bool {
        let exe_dir = Path::new(EXE).parent().expect("the exe's folder");
        if !Path::new(ENGINE).is_file() || !exe_dir.join("rusty_mods.dll").is_file() {
            eprintln!("SKIP mods_window: {ENGINE} or rusty_mods.dll is missing; run scripts/build-luau.sh and cargo build -p rusty-mods");
            return false;
        }
        fs::copy(ENGINE, exe_dir.join("rusty-luau.dll")).expect("copy the engine");
        true
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// True when the test cannot see a window (no display under Wine).
fn no_display() -> bool {
    if rterm::sys::is_wine() && std::env::var_os("DISPLAY").is_none() {
        eprintln!("NOTE: no DISPLAY under Wine; run through scripts/verify.sh (Xvfb). Skipped.");
        return true;
    }
    false
}

/// Starts rterm: the config, the sandbox's folders, the request log on, and `ms` milliseconds
/// of life (`--measure-ram` closes it). `tabs` are opened in the background at start.
fn start(sb: &Sandbox, config: &Path, ms: u64, tabs: &[&str]) -> Rterm {
    let mut command = Command::new(EXE);
    command
        .env_remove("RTERM_LATENCY_LOG")
        .env("APPDATA", sb.appdata())
        .env("LOCALAPPDATA", sb.localappdata())
        .env("RTERM_MODS_LOG", "1")
        .env("RTERM_FEED", "1")
        .arg("--config")
        .arg(config)
        .args(["--measure-ram", &ms.to_string(), "--cmd", IDLE]);
    for tab in tabs {
        command.args(["--tab", tab]);
    }
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map(Rterm::new)
        .expect("spawn rterm")
}

/// Waits for the window of the child to appear, then lets the start-up settle.
fn wait_for_window(child: &Rterm) -> user32::Hwnd {
    let hwnd = wait_window(child, 15);
    std::thread::sleep(Duration::from_millis(800));
    hwnd
}

/// Makes the active tab print `bytes`, as its program would: the window takes them from
/// `WM_COPYDATA` when `RTERM_FEED=1`.
fn feed_active_tab(hwnd: user32::Hwnd, bytes: &[u8]) {
    let data = user32::CopyDataStruct {
        data: 0,
        len: bytes.len() as u32,
        ptr: bytes.as_ptr().cast(),
    };
    // SAFETY: valid window handle; the message is synchronous, so `data` and `bytes` outlive
    // the call.
    unsafe { user32::SendMessageW(hwnd, user32::WM_COPYDATA, 0, &data as *const _ as isize) };
}

fn stderr_of(child: Rterm) -> String {
    let out = child.wait_with_output().expect("wait for rterm");
    assert!(out.status.success(), "status: {:?}", out.status);
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn with_no_mod_enabled_the_engine_is_never_loaded() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("none");
    // A mod exists, but nobody enabled it: the window must not even open the engine.
    sb.write_mod(
        "probe",
        "permissions = spawn\n",
        "rusty.log('never runs')\n",
    );
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("");
    let child = start(&sb, &config, 2500, &[]);
    let stderr = stderr_of(child);
    assert!(
        !stderr.contains("rterm: mods:"),
        "no mod is enabled, yet the mods ran; stderr: {stderr}"
    );
    assert!(!sb.mods_log().exists(), "the mods log was written");
}

#[test]
fn enabled_mods_see_events_make_requests_and_a_denied_request_is_refused() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("requests");
    sb.write_mod(
        "probe",
        "permissions = spawn\n",
        r#"
rusty.on("pane_opened", function(ev)
    rusty.pane.send_text("echo probe " .. ev.pane .. "\r", ev.pane)
end)
rusty.on("title_changed", function(ev)
    rusty.notify("title " .. ev.title)
    rusty.action("no_such_action")
end)
"#,
    );
    // No permission: its `send_text` is refused by the host, so the window never sees it.
    sb.write_mod(
        "denied",
        "",
        "rusty.on('startup', function() rusty.pane.send_text('never', 1) end)\n",
    );
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("probe, denied");
    let child = start(&sb, &config, 4000, &["ping.exe -n 61 127.0.0.1"]);
    let hwnd = wait_for_window(&child);
    feed_active_tab(hwnd, b"\x1b]0;hello title\x07");
    let stderr = stderr_of(child);

    assert!(
        stderr.contains("rterm: mods: enabled probe, denied"),
        "{stderr}"
    );
    assert!(stderr.contains("rterm: mods: engine loaded"), "{stderr}");
    // `pane_opened` ran for the first tab and for the background tab: both got their text.
    let sent = stderr
        .lines()
        .filter(|l| l.contains("rterm: mods: probe: send_text pane="))
        .count();
    let log = fs::read_to_string(sb.mods_log()).unwrap_or_default();
    assert!(
        sent >= 2,
        "send_text ran {sent} times; stderr: {stderr}; mods.log: {log}"
    );
    assert!(
        stderr.contains("rterm: mods: probe: notify probe: title hello title"),
        "stderr: {stderr}"
    );
    // The unknown action name is refused by the window itself.
    assert!(
        stderr.contains("rterm: mods: probe: refused run_action no_such_action"),
        "stderr: {stderr}"
    );
    // The denied request was refused by the host, when the mod made it.
    assert!(
        !stderr.contains("denied: send_text"),
        "a denied request reached the window; stderr: {stderr}"
    );
    let log = fs::read_to_string(sb.mods_log()).unwrap_or_default();
    assert!(
        log.contains("denied [error]") && log.contains("permission `spawn` was not granted"),
        "the host did not refuse the denied request; mods.log: {log}"
    );
}

#[test]
fn editing_a_mod_reloads_it_while_the_window_runs() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("reload");
    sb.write_mod(
        "greeter",
        "",
        "rusty.on('startup', function() rusty.notify('first') end)\n",
    );
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("greeter");
    let child = start(&sb, &config, 6000, &[]);
    wait_for_window(&child);
    fs::write(
        sb.mods_dir().join("greeter").join("init.luau"),
        "rusty.on('startup', function() rusty.notify('second') end)\n",
    )
    .expect("edit the mod");
    std::thread::sleep(Duration::from_millis(1500));
    let stderr = stderr_of(child);
    assert!(
        stderr.contains("rterm: mods: greeter: notify greeter: first"),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains("rterm: mods: reloading greeter"),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains("rterm: mods: greeter: notify greeter: second"),
        "the edited mod did not run; stderr: {stderr}"
    );
}

#[test]
fn a_mod_drives_tabs_and_panes_and_reads_what_the_window_knows() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("drive");
    let manifest = "permissions = spawn, pane_text\n
[setting.word]
label = Word
description = A word the test sets in the config.
type = text
default = unset
";
    sb.write_mod(
        "pilot",
        manifest,
        r#"
rusty.on("tab_opened", function() rusty.log("event tab_opened") end)
rusty.on("title_changed", function(ev)
    if ev.title ~= "go" then return end
    local first = rusty.tab.focused()
    rusty.log("tabs " .. #rusty.tab.list() .. " first " .. tostring(rusty.tab.list()[1].id == first))
    rusty.log("text " .. tostring(string.find(rusty.pane.text(), "marker", 1, true) ~= nil))
    local made = rusty.tab.open({ title = "made by a mod" })
    rusty.log("opened " .. tostring(made ~= first) .. " " .. tostring(rusty.tab.focused() == made))
    rusty.tab.set_title(made, "pinned name")
    rusty.log("title " .. rusty.tab.list()[2].title)
    local pane = rusty.pane.split("vertical")
    rusty.log("panes " .. #rusty.pane.list() .. " " .. tostring(rusty.pane.info(pane).tab == made))
    rusty.tab.focus(first)
    rusty.log("back " .. tostring(rusty.tab.focused() == first))
    rusty.log("setting " .. rusty.settings.get("word"))
    rusty.log("url " .. tostring(pcall(rusty.open_url, "https://example.com")))
    rusty.tab.close(made)
    rusty.log("left " .. #rusty.tab.list())
end)
"#,
    );
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.root.join("rusty.conf");
    let text = "[mods]\nenabled = \"pilot\"\n\n[mods.pilot]\nword = \"from the config\"\n";
    fs::write(&config, text).expect("config");
    let child = start(&sb, &config, 6000, &[]);
    let hwnd = wait_for_window(&child);
    feed_active_tab(hwnd, b"marker line\r\n\x1b]0;go\x07");
    let stderr = stderr_of(child);
    let log = fs::read_to_string(sb.mods_log()).unwrap_or_default();
    for line in [
        "tabs 1 first true",
        "text true",
        "opened true true",
        "title pinned name",
        "panes 2 true",
        "back true",
        "setting from the config",
        // No key press led to this handler: the link is refused.
        "url false",
        "left 1",
    ] {
        assert!(
            log.contains(line),
            "missing `{line}`; mods.log: {log}; stderr: {stderr}"
        );
    }
    // The tab the mod opened was announced once its handler returned.
    let opened = log.matches("event tab_opened").count();
    assert_eq!(opened, 2, "mods.log: {log}; stderr: {stderr}");
    assert!(stderr.contains("rterm: mods: pilot: tab.open"), "{stderr}");
}

#[test]
fn timers_run_and_a_bound_key_runs_its_function() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("timers");
    // `background`: the test window may not have the focus, and these timers must run anyway.
    sb.write_mod(
        "ticker",
        "",
        r#"
rusty.timer.after(50, function() rusty.log("after ran") end, { background = true })
local count, every = 0, nil
every = rusty.timer.every(250, function()
    count = count + 1
    rusty.log("tick " .. count)
    if count == 2 then rusty.timer.cancel(every) end
end, { background = true })
rusty.log("bind " .. tostring(rusty.keys.bind("f9", function() rusty.log("f9 pressed") end)))
rusty.log("taken " .. tostring(pcall(rusty.keys.bind, "ctrl+shift+c", function() end)))
rusty.log("palette " .. tostring(rusty.ui.palette.add({ id = "hi", title = "Say hi", run = function() end })))
"#,
    );
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("ticker");
    let child = start(&sb, &config, 5000, &[]);
    let hwnd = wait_for_window(&child);
    const VK_F9: usize = 0x78;
    // SAFETY: valid window handle; plain key messages.
    unsafe {
        user32::PostMessageW(hwnd, user32::WM_KEYDOWN, VK_F9, 0);
        user32::PostMessageW(hwnd, user32::WM_KEYUP, VK_F9, 0);
    }
    let stderr = stderr_of(child);
    let log = fs::read_to_string(sb.mods_log()).unwrap_or_default();
    for line in [
        "after ran",
        "tick 2",
        "bind true",
        // Ctrl+Shift+C is `copy` in [keys]: the user's keys win.
        "taken false",
        "palette true",
        "f9 pressed",
    ] {
        assert!(
            log.contains(line),
            "missing `{line}`; mods.log: {log}; stderr: {stderr}"
        );
    }
    assert!(
        !log.contains("tick 3"),
        "a cancelled timer ran; mods.log: {log}"
    );
}

#[test]
fn a_status_segment_shows_under_the_panes_and_a_click_runs_its_function() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("status");
    sb.write_mod(
        "bar",
        "",
        r#"
rusty.ui.status.segment({ id = "ping", text = "ping", on_click = function() rusty.log("segment clicked") end })
"#,
    );
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("bar");
    let child = start(&sb, &config, 5000, &[]);
    let hwnd = wait_for_window(&child);
    let mut client = user32::Rect::default();
    // SAFETY: valid window handle and a live RECT.
    unsafe { user32::GetClientRect(hwnd, &mut client) };
    // The first segment starts at cell 2 and has 4 cells: x = 30 is inside it for any cell
    // width from 6 to 12 pixels; the bar is the last rows of the client area.
    let (x, y) = (30_i32, client.height() - 4);
    let at = ((x as u16 as u32) | (y as u16 as u32) << 16) as i32 as isize;
    // SAFETY: valid window handle; plain mouse messages.
    unsafe {
        user32::PostMessageW(hwnd, user32::WM_MOUSEMOVE, 0, at);
        user32::PostMessageW(hwnd, user32::WM_LBUTTONDOWN, 1, at);
        user32::PostMessageW(hwnd, user32::WM_LBUTTONUP, 0, at);
    }
    let stderr = stderr_of(child);
    let log = fs::read_to_string(sb.mods_log()).unwrap_or_default();
    assert!(
        log.contains("segment clicked"),
        "mods.log: {log}; stderr: {stderr}"
    );
}

#[test]
fn a_mod_decorates_and_clears_a_tab() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("decor");
    sb.write_mod(
        "marks",
        "",
        r#"
local tab = rusty.tab.focused()
rusty.log("decorated " .. tostring(rusty.ui.tab.decorate(tab, { color = "warning", icon = "!", badge = "3" })))
rusty.log("missing " .. tostring(rusty.ui.tab.decorate(9999, { badge = "1" })))
rusty.log("cleared " .. tostring(rusty.ui.tab.clear(tab)))
rusty.log("cleared again " .. tostring(rusty.ui.tab.clear(tab)))
"#,
    );
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("marks");
    let child = start(&sb, &config, 4000, &[]);
    let _hwnd = wait_for_window(&child);
    let stderr = stderr_of(child);
    let log = fs::read_to_string(sb.mods_log()).unwrap_or_default();
    for line in [
        "decorated true",
        "missing false",
        "cleared true",
        "cleared again false",
    ] {
        assert!(
            log.contains(line),
            "missing `{line}`; mods.log: {log}; stderr: {stderr}"
        );
    }
}

#[test]
fn a_notification_shows_a_toast_and_its_timer_goes_with_it() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("toast");
    sb.write_mod("loud", "", "rusty.notify('hello there')\n");
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("loud");
    let child = start(&sb, &config, 4500, &[]);
    let _hwnd = wait_for_window(&child);
    let stderr = stderr_of(child);
    assert!(
        stderr.contains("notify loud: hello there"),
        "stderr: {stderr}"
    );
    // Debug builds log every SetTimer: the toast's one-shot timer (id 12) was armed.
    assert!(
        stderr.contains("SetTimer id=12"),
        "no toast timer; stderr: {stderr}"
    );
    // ...and it was killed when the toast went (the window lived longer than the toast).
    assert!(
        stderr.contains("KillTimer id=12"),
        "the toast timer stayed; stderr: {stderr}"
    );
}

#[test]
fn a_mod_reads_files_of_the_project_of_a_pane_and_nothing_outside() {
    let _serial = ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if no_display() {
        return;
    }
    let sb = Sandbox::new("fs");
    // A project with `.git`, the pane in a folder below it, and a file outside every scope.
    let repo = sb.root.join("repo");
    let deep = repo.join("src").join("deep");
    fs::create_dir_all(repo.join(".git")).expect("repo");
    fs::create_dir_all(&deep).expect("deep");
    fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/main\n").expect("HEAD");
    fs::write(sb.root.join("secret.txt"), "no").expect("secret");
    let secret = sb.root.join("secret.txt");
    let init = format!(
        r#"
rusty.keys.bind("f9", function()
    local git = rusty.fs.find_up(".git")
    rusty.log("found " .. tostring(git ~= nil))
    rusty.log("kind " .. tostring(rusty.fs.kind(git)))
    rusty.log("head " .. rusty.fs.read(rusty.path.join(git, "HEAD")))
    rusty.log("own " .. tostring(#rusty.fs.read(rusty.path.join(rusty.mod.info().dir, "mod.ini")) > 0))
    local ok, why = pcall(rusty.fs.read, [[{}]])
    rusty.log("secret " .. tostring(ok) .. " " .. tostring(why))
    rusty.log("secret kind " .. tostring(rusty.fs.kind([[{}]])))
    rusty.log("up " .. tostring(pcall(rusty.fs.find_up, "..")))
end)
"#,
        secret.display(),
        secret.display()
    );
    sb.write_mod("reader", "permissions = fs_read\n", &init);
    if !sb.engine_next_to_exe() {
        return;
    }
    let config = sb.config("reader");
    let child = start(&sb, &config, 5000, &[]);
    let hwnd = wait_for_window(&child);
    let cwd = format!("\x1b]9;9;{}\x07", deep.display());
    feed_active_tab(hwnd, cwd.as_bytes());
    std::thread::sleep(Duration::from_millis(300));
    const VK_F9: usize = 0x78;
    // SAFETY: valid window handle; plain key messages.
    unsafe {
        user32::PostMessageW(hwnd, user32::WM_KEYDOWN, VK_F9, 0);
        user32::PostMessageW(hwnd, user32::WM_KEYUP, VK_F9, 0);
    }
    let stderr = stderr_of(child);
    let log = fs::read_to_string(sb.mods_log()).unwrap_or_default();
    for line in [
        "found true",
        "kind dir",
        "head ref: refs/heads/main",
        "own true",
        "secret false",
        "outside the allowed folders",
        "secret kind nil",
        "up false",
    ] {
        assert!(
            log.contains(line),
            "missing `{line}`; mods.log: {log}; stderr: {stderr}"
        );
    }
}
