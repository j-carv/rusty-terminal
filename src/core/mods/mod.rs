//! Pure model of Luau mods: the manifest, the events the host sends, the requests a mod makes
//! back, the widgets of its popups, and its stored data.
//!
//! Nothing here runs Luau or touches the OS. The VM and the host glue use these types as data,
//! which keeps every rule (limits, permissions, validation) testable without a terminal.

pub mod actions;
pub mod color;
pub mod env;
pub mod events;
pub mod fs;
pub mod limits;
pub mod manifest;
pub mod settings;
pub mod status;
pub mod store;
pub mod toast;
pub mod value;
pub mod widgets;
