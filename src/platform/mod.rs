//! Win32 platform layer. Moves bytes and pixels; all logic lives in `core`.

pub mod clipboard;
pub mod crash;
pub mod fonts;
pub mod ime;
pub mod keyboard;
pub mod keylayout;
pub mod latency;
pub mod mods;
pub mod mouse;
pub mod perf;
pub mod pty;
pub mod render;
pub mod screenshot;
pub mod session;
pub mod shell;
pub mod spawn;
pub mod theme;
pub mod ui;
pub mod watch;
pub mod window;
