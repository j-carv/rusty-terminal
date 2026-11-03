//! Luau mods on the platform side: `rusty_mods.dll` (the host, built from `mods-dll/` and loaded only
//! when a mod is enabled) and the window's side of it. The rules live in `core::mods`; the host's code is in
//! `dll/` (compiled into the DLL, not into `rterm.exe`). See `docs/MODS.md`.

pub mod host;
pub mod loader;
