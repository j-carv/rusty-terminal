//! Pure terminal logic: parser, grid, scrollback, input encoding, layout, config.
//! No OS calls here, and the lint below rejects raw-pointer code in this tree.
#![forbid(unsafe_code)]

pub mod chan;
pub mod chrome;
pub mod commands;
pub mod config;
pub mod fallback;
pub mod glyphs;
pub mod graphics;
pub mod grid;
pub mod input;
pub mod layout;
pub mod menu;
pub mod modal;
pub mod mods;
pub mod paste;
pub mod scrollback;
pub mod search;
pub mod selection;
pub mod settings;
pub mod shellui;
pub mod snapshot;
pub mod style;
pub mod suggest;
pub mod vt;
pub mod width;

/// `clamp` for floats and other `PartialOrd` values, without its `min <= max` assertion. That
/// assertion formats both bounds, and for `f32` the formatting alone costs ~30 KB of `.exe`.
/// Same results as `clamp` when `lo <= hi`, including NaN passing through unchanged.
pub fn clamp_to<T: PartialOrd + Copy>(x: T, lo: T, hi: T) -> T {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}
