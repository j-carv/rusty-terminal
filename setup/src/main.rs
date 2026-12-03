//! `rusty-setup.exe`: the installer with a face. It carries the Rusty `.msi` and runs it
//! quietly with the choices made on its one screen, so everything the package does (files,
//! shortcuts, the entry in the system's list of apps, updates over an older version) is the
//! package's own work. `docs/INSTALL.md` has the details.
//!
//! `rusty-setup.exe /quiet` installs with the default choices and no window; the exit code
//! is the one of `msiexec`.

#![cfg_attr(windows, windows_subsystem = "windows")]

// Off Windows only the tests use these.
#[cfg_attr(not(windows), allow(dead_code))]
mod draw;
#[cfg_attr(not(windows), allow(dead_code))]
mod plan;

#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../src/sys/mod.rs"]
mod sys;

#[cfg(windows)]
#[path = "../../src/platform/setup/window.rs"]
mod window;

/// The `.msi`, put here by the build script (empty in a build without a package).
#[cfg(windows)]
static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.msi"));

#[cfg(windows)]
fn main() {
    let quiet = std::env::args()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case("/quiet") || a.eq_ignore_ascii_case("--quiet"));
    if quiet {
        std::process::exit(window::install_quietly(PAYLOAD) as i32);
    }
    window::run(PAYLOAD);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("rusty-setup: this installer only runs on Windows");
    std::process::exit(1);
}
