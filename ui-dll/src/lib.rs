//! `rusty_ui.dll`: the settings TUI, outside `rterm.exe` (docs/MODAL-UI.md). It is the same code
//! as the `rusty-config` program: `src/core` (the pure rules and the settings schema) and `src/ui`
//! (the screens and the state machine), included by `#[path]`. The C ABI is in `exports`; the
//! executable loads the DLL only when the settings modal opens.
//!
//! The lints are allowed here: the same sources are compiled for a crate that uses only part of
//! them, so some items are unused by design.
#![allow(dead_code, unused_imports)]

// The sources name the library crate `rterm` (`rterm::core::...`); inside this crate that name
// is the crate itself.
extern crate self as rterm;

#[path = "../../src/core/mod.rs"]
pub mod core;

#[path = "../../src/ui/mod.rs"]
pub mod ui;

#[path = "../../src/platform/ui/dll/exports.rs"]
pub mod exports;
