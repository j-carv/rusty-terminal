//! The mod host end to end (Windows only; under Wine in `scripts/verify.sh`): the real
//! `rusty-luau.dll` from `scripts/build-luau.sh`, a VM per mod, and mods written to a temporary
//! folder. Each test says what a mod asks for and checks what the host queued, logged and
//! disabled. Without the DLL (no mingw on this machine) the tests say so and pass.
#![cfg(windows)]

use rterm::core::config::{KeyChord, KeyName};
use rterm::core::mods::actions::Action;
use rterm::core::mods::events::{Event, KeyPress, OutputLine, Verdict};
use rterm::core::mods::value::Value;
use rterm::platform::mods::host::{Host, Options};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The engine that `scripts/build-luau.sh` writes.
const ENGINE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/target/mods/rusty-luau.dll");

/// The mods DLL (`rusty_mods.dll`, built from `mods-dll/`) that the profile folder of this test
/// program holds. `scripts/verify.sh` builds it before the tests.
fn mods_dll() -> PathBuf {
    let exe = std::env::current_exe().expect("the test program");
    exe.parent()
        .and_then(Path::parent)
        .expect("the profile folder")
        .join("rusty_mods.dll")
}

/// A folder of mods for one test, removed when the test ends.
struct Folder {
    root: PathBuf,
}

impl Folder {
    fn new(test: &str) -> Folder {
        let root = std::env::temp_dir().join(format!("rterm-mods-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp folder");
        Folder { root }
    }

    /// Writes mod `name`: a `mod.ini` with the extra lines, and `init.luau`.
    fn write(&self, name: &str, extra: &str, init: &str) {
        let dir = self.root.join(name);
        fs::create_dir_all(&dir).expect("mod folder");
        let ini = format!("name = {name}\nversion = 1.0.0\nmain = init.luau\napi = 1\n{extra}");
        fs::write(dir.join("mod.ini"), ini).expect("mod.ini");
        fs::write(dir.join("init.luau"), init).expect("init.luau");
    }

    fn host(&self) -> Host {
        Host::new(Options {
            mods_dir: self.root.clone(),
            data_dir: Some(self.root.join("mod-data")),
            log_path: Some(self.log()),
            engine_path: Some(PathBuf::from(ENGINE)),
            module_path: Some(mods_dll()),
        })
    }

    fn log(&self) -> PathBuf {
        self.root.join("mods.log")
    }

    fn log_text(&self) -> String {
        fs::read_to_string(self.log()).unwrap_or_default()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// True when the engine is there. Without it (no mingw when it was built) the test says so.
fn engine_built() -> bool {
    if Path::new(ENGINE).is_file() && mods_dll().is_file() {
        return true;
    }
    eprintln!("SKIP mods_host: {ENGINE} or the mods DLL is missing; run scripts/build-luau.sh and cargo build -p rusty-mods (needs mingw-w64)");
    false
}

fn tab(id: u32) -> Event {
    Event::TabOpened(id)
}

fn actions(host: &mut Host) -> Vec<Action> {
    host.take_requests().into_iter().map(|r| r.action).collect()
}

#[test]
fn without_any_mod_nothing_is_loaded_or_dispatched() {
    let mut host = Host::new(Options {
        mods_dir: PathBuf::from("does-not-exist"),
        data_dir: None,
        log_path: None,
        engine_path: Some(PathBuf::from("does-not-exist.dll")),
        module_path: None,
    });
    host.enable(&[]);
    assert!(host.statuses().is_empty());
    assert_eq!(host.dispatch(&tab(1)), Verdict::Pass);
    assert!(host.take_notices().is_empty());
}

#[test]
fn without_the_engine_the_mod_is_disabled_and_the_host_goes_on() {
    let folder = Folder::new("no-engine");
    folder.write("plain", "", "rusty.log('never runs')\n");
    let mut host = Host::new(Options {
        mods_dir: folder.root.clone(),
        data_dir: Some(folder.root.join("mod-data")),
        log_path: Some(folder.log()),
        engine_path: Some(folder.root.join("missing.dll")),
        module_path: Some(mods_dll()),
    });
    host.enable(&["plain"]);
    let status = host.statuses().remove(0);
    assert!(!status.active);
    assert!(status.reason.as_deref().unwrap_or("").contains("not found"));
    assert_eq!(host.dispatch(&tab(1)), Verdict::Pass);
}

#[test]
fn a_sample_mod_subscribes_logs_notifies_and_keeps_its_data() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("sample");
    folder.write(
        "greeter",
        "",
        r#"
rusty.on("tab_opened", function(ev)
    local n = (rusty.store.get("count") or 0) + 1
    rusty.store.set("count", n)
    rusty.store.set("last", "tab " .. ev.tab)
    rusty.log("tab " .. ev.tab .. " opened")
    rusty.notify("tab " .. ev.tab .. " #" .. n)
end)
"#,
    );
    let mut host = folder.host();
    host.enable(&["greeter"]);
    let status = host.statuses().remove(0);
    assert!(status.active, "{status:?}");
    assert_eq!(status.version, "1.0.0");

    assert_eq!(host.dispatch(&tab(7)), Verdict::Pass);
    assert_eq!(
        actions(&mut host),
        [Action::Notify("greeter: tab 7 #1".into())]
    );
    assert!(folder.log_text().contains("greeter [info] tab 7 opened"));

    host.flush();
    let store = fs::read_to_string(
        folder
            .root
            .join("mod-data")
            .join("greeter")
            .join("store.txt"),
    )
    .unwrap();
    assert!(store.starts_with("rusty-store 1"), "{store}");
    assert!(store.contains("t last tab 7"), "{store}");

    // A new host (a restart) finds the data the first one saved.
    drop(host);
    let mut again = folder.host();
    again.enable(&["greeter"]);
    again.dispatch(&tab(8));
    assert_eq!(
        actions(&mut again),
        [Action::Notify("greeter: tab 8 #2".into())]
    );
}

#[test]
fn a_denied_action_is_refused_and_the_mod_keeps_running() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("denied");
    folder.write(
        "spawner",
        "",
        r#"
rusty.on("tab_opened", function(ev)
    local ok, err = pcall(rusty.pane.send_text, "rm -rf\n", 3)
    rusty.log("send " .. tostring(ok) .. " " .. tostring(err))
    ok, err = pcall(rusty.action, "paste")
    rusty.log("paste " .. tostring(ok) .. " " .. tostring(err))
    rusty.action("toggle_zoom_pane")
end)
"#,
    );
    let mut host = folder.host();
    host.enable(&["spawner"]);
    host.dispatch(&tab(1));
    assert_eq!(
        actions(&mut host),
        [Action::RunAction("toggle_zoom_pane".into())]
    );
    let log = folder.log_text();
    assert!(log.contains("permission `spawn` was not granted"), "{log}");
    assert!(
        log.contains("permission `clipboard` was not granted"),
        "{log}"
    );
    assert!(host.statuses()[0].active);
}

#[test]
fn a_granted_permission_lets_the_action_through() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("granted");
    folder.write(
        "typer",
        "permissions = spawn\n",
        r#"rusty.on("tab_opened", function() rusty.pane.send_text("ls\n", 3) end)"#,
    );
    let mut host = folder.host();
    host.enable(&["typer"]);
    host.dispatch(&tab(1));
    assert_eq!(
        actions(&mut host),
        [Action::SendText {
            pane: 3,
            text: "ls\n".into()
        }]
    );
}

#[test]
fn pane_text_events_need_the_pane_text_permission() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("pane-text");
    folder.write(
        "peek",
        "",
        r#"rusty.on("output_line", function(ev) rusty.log(ev.text) end)"#,
    );
    folder.write(
        "reader",
        "permissions = pane_text\n",
        r#"rusty.on("output_line", function(ev) rusty.log("line " .. ev.pane .. ": " .. ev.text) end)"#,
    );
    let mut host = folder.host();
    host.enable(&["peek", "reader"]);
    let statuses = host.statuses();
    assert!(!statuses[0].active);
    assert!(statuses[0]
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("permission `pane_text` was not granted"));
    assert!(statuses[1].active);
    host.dispatch(&Event::OutputLine(OutputLine {
        pane: 4,
        text: "hello".into(),
    }));
    assert!(folder.log_text().contains("reader [info] line 4: hello"));
}

#[test]
fn an_endless_loop_is_stopped_within_its_budget_and_the_others_keep_working() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("looper");
    folder.write(
        "looper",
        "time_ms = 50\n",
        "rusty.on(\"tab_opened\", function() while true do end end)\n",
    );
    folder.write(
        "greeter",
        "",
        r#"rusty.on("tab_opened", function(ev) rusty.notify("hi " .. ev.tab) end)"#,
    );
    let mut host = folder.host();
    host.enable(&["looper", "greeter"]);

    let started = Instant::now();
    host.dispatch(&tab(2));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    let statuses = host.statuses();
    assert!(!statuses[0].active);
    assert!(statuses[0]
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("time budget"));
    assert!(statuses[1].active);
    assert_eq!(actions(&mut host), [Action::Notify("greeter: hi 2".into())]);

    let notices = host.take_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].mod_name, "looper");
    assert!(folder
        .log_text()
        .contains("looper [host] disabled: ran past its time budget"));
}

#[test]
fn a_mod_that_keeps_failing_is_disabled_at_the_fifth_error() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("flaky");
    folder.write(
        "flaky",
        "",
        r#"rusty.on("tab_opened", function() error("boom") end)"#,
    );
    let mut host = folder.host();
    host.enable(&["flaky"]);
    for _ in 0..4 {
        host.dispatch(&tab(1));
    }
    assert!(host.statuses()[0].active);
    host.dispatch(&tab(1));
    let status = host.statuses().remove(0);
    assert!(!status.active);
    assert!(status
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("too many errors"));
    assert!(folder.log_text().contains("boom"));
}

#[test]
fn the_memory_cap_disables_the_mod() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("hungry");
    folder.write(
        "hungry",
        "memory_mb = 1\n",
        "local t = {}\nfor i = 1, 10000000 do t[i] = i end\n",
    );
    let mut host = folder.host();
    host.enable(&["hungry"]);
    let status = host.statuses().remove(0);
    assert!(!status.active);
    assert!(status
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("memory limit"));
}

#[test]
fn require_reads_files_of_the_mod_folder_only() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("modular");
    folder.write(
        "modular",
        "",
        r#"
local util = require("util")
rusty.on("tab_opened", function() rusty.log("double " .. util.double(21)) end)
local ok = pcall(require, "../secret")
rusty.log("escape " .. tostring(ok))
"#,
    );
    fs::write(
        folder.root.join("modular").join("util.luau"),
        "return { double = function(x) return x * 2 end }\n",
    )
    .unwrap();
    let mut host = folder.host();
    host.enable(&["modular"]);
    assert!(host.statuses()[0].active);
    host.dispatch(&tab(1));
    let log = folder.log_text();
    assert!(log.contains("modular [info] double 42"), "{log}");
    assert!(log.contains("modular [info] escape false"), "{log}");
}

#[test]
fn a_compile_error_leaves_the_mod_disabled_with_its_line() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("broken");
    folder.write("broken", "", "local = 1\n");
    let mut host = folder.host();
    host.enable(&["broken"]);
    let status = host.statuses().remove(0);
    assert!(!status.active);
    assert!(
        status
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("init.luau:1:"),
        "{status:?}"
    );
}

#[test]
fn the_api_and_the_sandbox_are_what_the_docs_say() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("info");
    folder.write(
        "info",
        "",
        r#"
rusty.log("api " .. rusty.api.version())
local info = rusty.mod.info()
rusty.log("mod " .. info.name .. " " .. info.version .. " " .. info.api)
rusty.log("sandbox " .. tostring(os) .. " " .. tostring(io) .. " " .. tostring(debug) .. " " .. tostring(load))
"#,
    );
    let mut host = folder.host();
    host.enable(&["info"]);
    assert!(host.statuses()[0].active);
    let log = folder.log_text();
    assert!(log.contains("info [info] api 1"), "{log}");
    assert!(log.contains("info [info] mod info 1.0.0 1"), "{log}");
    assert!(log.contains("info [info] sandbox nil nil nil nil"), "{log}");
}

#[test]
fn a_key_handler_can_consume_a_key() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("grabber");
    folder.write(
        "grabber",
        "",
        r#"rusty.on("key", function(ev) if ev.key == "f12" then return "consume" end end)"#,
    );
    let mut host = folder.host();
    host.enable(&["grabber"]);
    let key = |key: KeyName| {
        Event::Key(KeyPress {
            pane: 1,
            chord: KeyChord {
                ctrl: false,
                alt: false,
                shift: false,
                key,
            },
        })
    };
    assert_eq!(host.dispatch(&key(KeyName::F(12))), Verdict::Consume);
    assert_eq!(host.dispatch(&key(KeyName::Char('a'))), Verdict::Pass);
}

#[test]
fn off_stops_a_handler_and_the_startup_event_runs_once_per_load() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("unsub");
    folder.write(
        "unsub",
        "",
        r#"
rusty.on("startup", function() rusty.log("started") end)
local id = rusty.on("tab_closed", function() rusty.log("closed") end)
rusty.log("off " .. tostring(rusty.off(id)) .. " " .. tostring(rusty.off(id)))
"#,
    );
    let mut host = folder.host();
    host.enable(&["unsub"]);
    host.dispatch(&Event::TabClosed(1));
    let log = folder.log_text();
    assert!(log.contains("unsub [info] started"), "{log}");
    assert!(log.contains("unsub [info] off true false"), "{log}");
    assert!(!log.contains("closed"), "{log}");
}

#[test]
fn a_request_made_before_a_mod_is_stopped_still_goes_out() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("orphan");
    folder.write(
        "queuer",
        "time_ms = 50\n",
        r#"rusty.on("tab_opened", function() rusty.action("toggle_zoom_pane") while true do end end)"#,
    );
    let mut host = folder.host();
    host.enable(&["queuer"]);
    host.dispatch(&tab(1));
    assert!(!host.statuses()[0].active);
    assert_eq!(
        actions(&mut host),
        [Action::RunAction("toggle_zoom_pane".into())]
    );
    assert!(actions(&mut host).is_empty());
}

// ----- phase 2b: settings, the pure functions and the window's answers -----

const SETTINGS: &str = "
[setting.greeting]
label = Greeting
description = What the mod says.
type = text
default = hello

[setting.limit]
label = Limit
description = How many times.
type = int
default = 5
min = 1
max = 10
";

#[test]
fn a_setting_has_its_default_until_the_config_gives_a_value() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("settings");
    let init = "rusty.on('tab_opened', function()
  rusty.log(rusty.settings.get('greeting') .. ' ' .. tostring(rusty.settings.get('limit')))
end)\n";
    folder.write("conf", SETTINGS, init);
    let mut host = folder.host();
    host.enable(&["conf"]);
    host.dispatch(&tab(1));
    assert!(
        folder.log_text().contains("hello 5"),
        "{}",
        folder.log_text()
    );

    let given = |key: &str, text: &str| ("conf".to_string(), key.to_string(), text.to_string());
    host.set_settings(&[given("greeting", "oi"), given("limit", "99")]);
    host.dispatch(&tab(2));
    // 99 is over the maximum: the default stays and the user is told.
    assert!(folder.log_text().contains("oi 5"), "{}", folder.log_text());
    let notices = host.take_notices();
    assert!(
        notices.iter().any(|n| n.message.contains("limit")),
        "{notices:?}"
    );
}

#[test]
fn a_setting_that_was_not_declared_is_an_error_for_the_mod() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("settings-unknown");
    let init = "local ok, why = pcall(rusty.settings.get, 'nope')
rusty.log('asked: ' .. tostring(ok) .. ' ' .. tostring(why))\n";
    folder.write("conf", SETTINGS, init);
    let mut host = folder.host();
    host.enable(&["conf"]);
    assert!(
        folder.log_text().contains("asked: false"),
        "{}",
        folder.log_text()
    );
}

#[test]
fn the_functions_that_need_nothing_from_the_window_answer_by_themselves() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("pure");
    let init = "local t = rusty.time.now()
rusty.log('year ' .. tostring(t.year >= 2024))
rusty.log('fmt ' .. rusty.time.format('%Y-%m-%d', { year = 2026, month = 3, day = 9, hour = 0, min = 0, sec = 0 }))
rusty.log('os ' .. rusty.os.name())
rusty.log('join ' .. rusty.path.join('C:\\\\a', 'b.txt'))
rusty.log('base ' .. rusty.path.basename('C:\\\\a\\\\b.txt'))
rusty.log('dir ' .. rusty.path.dirname('C:\\\\a\\\\b.txt'))
rusty.log('width ' .. tostring(rusty.str.width('ab')))
rusty.log('cut ' .. rusty.str.truncate('abcdef', 4))
rusty.log('secret ' .. tostring(rusty.env('MY_API_TOKEN')))
rusty.log('has ' .. tostring(rusty.api.has('rusty.tab.open')) .. ' ' .. tostring(rusty.api.has('rusty.nope')))\n";
    folder.write("pure", "", init);
    let mut host = folder.host();
    host.enable(&["pure"]);
    let log = folder.log_text();
    for line in [
        "year true",
        "fmt 2026-03-09",
        "os windows",
        "join C:\\a\\b.txt",
        "base b.txt",
        "dir C:\\a",
        "width 2",
        "secret nil",
        "has true false",
    ] {
        assert!(log.contains(line), "missing `{line}` in:\n{log}");
    }
    assert!(log.contains("cut abc"), "{log}");
    assert!(host.statuses()[0].active, "{:?}", host.statuses());
}

#[test]
fn what_only_the_window_knows_is_asked_while_the_mod_runs() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("ask");
    let init = "rusty.on('tab_opened', function(tab)
  local id = rusty.tab.open({ profile = 'dev' })
  rusty.log('opened ' .. tostring(id))
  rusty.log('focused ' .. tostring(rusty.pane.focused()))
  local ok, why = pcall(rusty.tab.close, 7)
  rusty.log('close ' .. tostring(ok) .. ' ' .. tostring(why))
end)\n";
    folder.write("asker", "permissions = spawn\n", init);
    let mut host = folder.host();
    host.enable(&["asker"]);
    let mut asked = Vec::new();
    let mut ask = |who: &str, name: &str, args: &[Value]| {
        asked.push(format!("{who} {name} {args:?}"));
        match name {
            "tab.open" => Ok(Value::Number(42.0)),
            "pane.focused" => Ok(Value::Number(3.0)),
            _ => Err("no such tab".to_string()),
        }
    };
    host.dispatch_with(&tab(1), &mut ask);
    let log = folder.log_text();
    assert!(log.contains("opened 42"), "{log}");
    assert!(log.contains("focused 3"), "{log}");
    assert!(log.contains("close false"), "{log}");
    assert!(log.contains("no such tab"), "{log}");
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(asked[0].starts_with("asker tab.open"), "{asked:?}");
    assert!(asked[0].contains("dev"), "{asked:?}");
}

#[test]
fn a_window_function_needs_its_permission_and_a_window() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("ask-denied");
    let init = "local ok, why = pcall(rusty.tab.open)
rusty.log('open ' .. tostring(ok) .. ' ' .. tostring(why))
local ok2, why2 = pcall(rusty.tab.list)
rusty.log('list ' .. tostring(ok2) .. ' ' .. tostring(why2))\n";
    folder.write("plain", "", init);
    let mut host = folder.host();
    host.enable(&["plain"]);
    let log = folder.log_text();
    assert!(log.contains("open false"), "{log}");
    assert!(log.contains("spawn"), "{log}");
    assert!(log.contains("list false"), "{log}");
    assert!(log.contains("no window"), "{log}");
    assert!(host.statuses()[0].active, "{:?}", host.statuses());
}

// ----- phase 2b: timers, bound keys and palette entries -----

/// An answer for the questions these tests do not care about.
fn agree(_who: &str, _name: &str, _args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(true))
}

#[test]
fn timers_run_when_due_and_only_the_background_ones_without_focus() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("timers");
    let init = "rusty.timer.after(0, function() rusty.log('front ran') end)
rusty.timer.after(0, function() rusty.log('back ran') end, { background = true })
local id = rusty.timer.every(250, function() rusty.log('every ran') end)
rusty.log('cancel ' .. tostring(rusty.timer.cancel(id)) .. ' ' .. tostring(rusty.timer.cancel(id)))
rusty.log('short ' .. tostring(pcall(rusty.timer.every, 100, function() end)))\n";
    folder.write("clock", "", init);
    let mut host = folder.host();
    host.enable(&["clock"]);
    assert_eq!(host.timers(), (Some(0), Some(0)));
    // Not in front: only the background timer runs, the other one waits.
    host.tick_with(false, &mut agree);
    let log = folder.log_text();
    assert!(
        log.contains("back ran") && !log.contains("front ran"),
        "{log}"
    );
    assert_eq!(host.timers(), (Some(0), None));
    host.tick_with(true, &mut agree);
    let log = folder.log_text();
    assert!(log.contains("front ran"), "{log}");
    assert!(log.contains("cancel true false"), "{log}");
    assert!(log.contains("short false"), "{log}");
    assert!(!log.contains("every ran"), "{log}");
    assert_eq!(host.timers(), (None, None));
}

#[test]
fn a_repeating_timer_gets_its_next_time_after_it_runs() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("timer-every");
    folder.write(
        "beat",
        "",
        "rusty.timer.every(250, function() rusty.log('beat') end)\n",
    );
    let mut host = folder.host();
    host.enable(&["beat"]);
    std::thread::sleep(Duration::from_millis(300));
    host.tick_with(true, &mut agree);
    host.tick_with(true, &mut agree);
    assert_eq!(folder.log_text().matches("[info] beat").count(), 1);
    let (next, background) = host.timers();
    assert!(next.is_some_and(|ms| ms > 100 && ms <= 250), "{next:?}");
    assert_eq!(background, None);
}

#[test]
fn a_bound_key_and_a_palette_entry_run_their_functions_when_the_window_says_so() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("callbacks");
    let init = "rusty.on('tab_opened', function()
  rusty.keys.bind('ctrl+alt+g', function() rusty.log('key ran') end)
  rusty.ui.palette.add({ id = 'hi', title = 'Say hi', run = function() rusty.log('entry ran') end })
  local ok, why = pcall(rusty.keys.bind, 'ctrl+c', function() end)
  rusty.log('refused ' .. tostring(ok) .. ' ' .. tostring(why))
  rusty.log('no title ' .. tostring(pcall(rusty.ui.palette.add, { id = 'x', run = function() end })))
end)\n";
    folder.write("binder", "", init);
    let mut host = folder.host();
    host.enable(&["binder"]);
    let mut asked: Vec<(String, Vec<Value>)> = Vec::new();
    let mut ask = |_who: &str, name: &str, args: &[Value]| {
        asked.push((name.to_string(), args.to_vec()));
        match args.first() {
            Some(Value::Str(chord)) if chord == "ctrl+c" => Err("bound in [keys]".to_string()),
            _ => Ok(Value::Bool(true)),
        }
    };
    host.dispatch_with(&tab(1), &mut ask);
    let callback = |name: &str| {
        let (_, args) = asked.iter().find(|(n, _)| n == name).expect(name);
        match args.last() {
            Some(Value::Number(id)) => *id as u32,
            other => panic!("{name}: {other:?}"),
        }
    };
    let (key, entry) = (callback("keys.bind"), callback("palette.add"));
    assert!(host.invoke_with("binder", key, &mut agree));
    assert!(host.invoke_with("binder", entry, &mut agree));
    assert!(!host.invoke_with("binder", 999, &mut agree));
    assert!(!host.invoke_with("nobody", key, &mut agree));
    let log = folder.log_text();
    for line in ["key ran", "entry ran", "refused false", "no title false"] {
        assert!(log.contains(line), "missing `{line}` in:\n{log}");
    }
    assert!(log.contains("bound in [keys]"), "{log}");
}

#[test]
fn status_segments_are_checked_and_asked_of_the_window() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("status");
    let init = "rusty.on('tab_opened', function()
  rusty.ui.status.segment({ id = 'a', text = 'hello', color = 'accent', align = 'right', tooltip = 'tip', on_click = function() rusty.log('clicked') end })
  rusty.ui.status.segment({ id = 'b', text = 'plain' })
  rusty.log('color ' .. tostring(pcall(rusty.ui.status.segment, { id = 'c', text = 'x', color = 'pink' })))
  rusty.log('align ' .. tostring(pcall(rusty.ui.status.segment, { id = 'c', text = 'x', align = 'middle' })))
  rusty.log('wide ' .. tostring(pcall(rusty.ui.status.segment, { id = 'c', text = string.rep('x', 65) })))
  rusty.log('lines ' .. tostring(pcall(rusty.ui.status.segment, { id = 'c', text = 'a\\nb' })))
  rusty.log('noid ' .. tostring(pcall(rusty.ui.status.segment, { text = 'x' })))
  rusty.log('removed ' .. tostring(rusty.ui.status.remove('a')))
end)\n";
    folder.write("bar", "", init);
    let mut host = folder.host();
    host.enable(&["bar"]);
    let mut asked: Vec<(String, Vec<Value>)> = Vec::new();
    let mut ask = |_who: &str, name: &str, args: &[Value]| {
        asked.push((name.to_string(), args.to_vec()));
        Ok(Value::Bool(true))
    };
    host.dispatch_with(&tab(1), &mut ask);
    let segments: Vec<_> = asked
        .iter()
        .filter(|(n, _)| n == "status.segment")
        .collect();
    assert_eq!(segments.len(), 2, "{asked:?}");
    let first = &segments[0].1;
    assert_eq!(first[0], Value::Str("a".into()));
    assert_eq!(first[2], Value::Str("accent".into()));
    assert_eq!(first[3], Value::Bool(true));
    assert!(matches!(first[4], Value::Number(_)), "{first:?}");
    assert_eq!(segments[1].1[4], Value::Nil);
    let log = folder.log_text();
    for line in [
        "color false",
        "align false",
        "wide false",
        "lines false",
        "noid false",
        "removed true",
    ] {
        assert!(log.contains(line), "missing `{line}` in:\n{log}");
    }
    // The segment that was removed no longer has a click function.
    let Value::Number(id) = first[4] else {
        unreachable!()
    };
    assert!(!host.invoke_with("bar", id as u32, &mut agree));
}

#[test]
fn tab_decorations_are_checked_and_asked_of_the_window() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("decor");
    let init = "rusty.on('tab_opened', function()
  rusty.ui.tab.decorate(7, { color = '#ff8800', icon = '!', badge = '12' })
  rusty.log('color ' .. tostring(pcall(rusty.ui.tab.decorate, 7, { color = 'pink' })))
  rusty.log('icon ' .. tostring(pcall(rusty.ui.tab.decorate, 7, { icon = 'abc' })))
  rusty.log('badge ' .. tostring(pcall(rusty.ui.tab.decorate, 7, { badge = '12345' })))
  rusty.log('tab ' .. tostring(pcall(rusty.ui.tab.decorate, 'x', {})))
  rusty.ui.tab.clear(7)
end)\n";
    folder.write("decor", "", init);
    let mut host = folder.host();
    host.enable(&["decor"]);
    let mut asked: Vec<(String, Vec<Value>)> = Vec::new();
    let mut ask = |_who: &str, name: &str, args: &[Value]| {
        asked.push((name.to_string(), args.to_vec()));
        Ok(Value::Bool(true))
    };
    host.dispatch_with(&tab(1), &mut ask);
    let names: Vec<&str> = asked.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["tab.decorate", "tab.clear"], "{asked:?}");
    assert_eq!(
        asked[0].1,
        [
            Value::Number(7.0),
            Value::Str("#ff8800".into()),
            Value::Str("!".into()),
            Value::Str("12".into())
        ]
    );
    let log = folder.log_text();
    for line in ["color false", "icon false", "badge false", "tab false"] {
        assert!(log.contains(line), "missing `{line}` in:\n{log}");
    }
}

#[test]
fn reading_files_needs_the_fs_read_permission() {
    if !engine_built() {
        return;
    }
    let folder = Folder::new("nofs");
    let init = "rusty.on('tab_opened', function()
  rusty.log('read ' .. tostring(pcall(rusty.fs.read, 'C:\\\\x.txt')))
end)\n";
    folder.write("nofs", "", init);
    let mut host = folder.host();
    host.enable(&["nofs"]);
    let mut asked: Vec<String> = Vec::new();
    let mut ask = |_who: &str, name: &str, _args: &[Value]| {
        asked.push(name.to_string());
        Ok(Value::Bool(true))
    };
    host.dispatch_with(&tab(1), &mut ask);
    assert!(asked.is_empty(), "the window was asked: {asked:?}");
    let log = folder.log_text();
    assert!(log.contains("read false"), "{log}");
}
