//! The settings TUI as a library: event decoding, the cell buffer with its diffing presenter, the
//! screens and the state machine (`App`). It has no operating-system code: the bytes come in as
//! events and go out as VT bytes. Two crates compile this same source through `#[path]`: the
//! `rusty-config` executable (the backend in `src/bin/rusty_config/term.rs`) and `rusty_ui.dll`
//! (`ui-dll/`), which `rterm.exe` loads to draw the settings modal (docs/MODAL-UI.md).

pub mod app;
pub mod commands;
pub mod decode;
pub mod dialogs;
pub mod event;
pub mod host;
pub mod layout;
pub mod logo;
pub mod logo_image;
pub mod palette;
pub mod profiles;
pub mod screen;
pub mod script;
pub mod view;
pub mod widgets;
