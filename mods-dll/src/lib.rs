//! `rusty_mods.dll`: the mods host, outside `rterm.exe` so that the exe carries none of it (docs/
//! ENVIRONMENT.md, "Passe de tamanho D"). It is the same code as the terminal's: `src/core` (the
//! pure rules of the mods) and `src/platform/mods/dll` (the host and the Luau glue), included by
//! `#[path]`. The C ABI is in `exports` (see its documentation); `rterm.exe` loads it only when a
//! mod is enabled, and the DLL loads `rusty-luau.dll` itself.
//!
//! The lints are allowed here: the same sources are compiled for a crate that uses only the part
//! of them the host needs, so some items are unused by design.
#![allow(dead_code, unused_imports)]

#[path = "../../src/core/mod.rs"]
pub mod core;

#[cfg(windows)]
#[path = "../../src/sys/mod.rs"]
pub mod sys;

#[cfg(windows)]
#[path = "../../src/platform/mods/dll/luau.rs"]
pub mod luau;

#[cfg(windows)]
#[path = "../../src/platform/mods/dll/host.rs"]
pub mod host;

#[cfg(windows)]
#[path = "../../src/platform/mods/dll/exports.rs"]
pub mod exports;
