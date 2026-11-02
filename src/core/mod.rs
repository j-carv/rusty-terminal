//! Pure terminal logic: parser, grid, scrollback, input encoding, layout, config.
//! No OS calls here, and the lint below rejects raw-pointer code in this tree.
#![forbid(unsafe_code)]

pub mod chan;
pub mod chrome;
pub mod config;
pub mod fallback;
pub mod glyphs;
pub mod graphics;
pub mod grid;
pub mod input;
pub mod layout;
pub mod mods;
pub mod scrollback;
pub mod search;
pub mod selection;
pub mod settings;
pub mod shellui;
pub mod snapshot;
pub mod style;
pub mod vt;
pub mod width;
