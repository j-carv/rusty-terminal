//! Interactive settings (`rusty-config`): the schema of every config key, in-place editing of
//! the config file, theme presets, key-chord helpers and search. All pure, so it is tested
//! without a terminal; the TUI lives in `src/bin/rusty_config/`.

pub mod chords;
pub mod file;
pub mod ini;
pub mod presets;
pub mod schema;
pub mod search;
pub mod store;

pub use schema::{Category, Kind, Setting, SETTINGS};
pub use store::{ProfileEntry, Store};
