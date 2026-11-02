//! Luau mods on the platform side: the engine (`rusty-luau.dll`, loaded on demand) and the host
//! that runs each mod in its own VM. The rules live in `core::mods`; this module only moves them
//! to and from the engine. See `docs/MODS.md` and `mods/engine/rusty_luau.h`.

pub mod ffi;
pub mod host;
