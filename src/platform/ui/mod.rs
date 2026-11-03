//! The settings modal's host side: `rusty_ui.dll` (the settings TUI, built from `ui-dll/`), loaded when
//! the modal opens. The window draws it (`window/modal.rs`); the rules of the contract are in
//! `core::modal`, and the DLL's half is `dll/exports.rs`.

pub mod loader;
