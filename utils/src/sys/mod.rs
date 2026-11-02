//! The only place with `unsafe`: hand-written system bindings (Win32 on Windows, libc symbols
//! that `std` already links on Unix). Every block carries a `// SAFETY:` comment.
//!
//! Both back ends expose the same portable surface (see the `pub use` below); anything that
//! only makes sense on one OS lives behind `cfg` in that back end.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;
