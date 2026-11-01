//! rterm: terminal leve para Windows.
//!
//! `core` e puro (sem Win32, sem `unsafe`) e compila em qualquer SO.
//! `platform` e `sys` so existem no Windows.

pub mod core;
#[cfg(windows)]
pub mod platform;
#[cfg(windows)]
pub mod sys;
