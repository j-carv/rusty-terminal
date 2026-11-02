//! Rusty prompt: fast native prompt engine (git status without spawning `git`, themes, shell glue).

pub mod ansi;
pub mod cli;
pub mod config;
pub mod facts;
pub mod git;
pub mod ini;
pub mod path;
pub mod preview;
pub mod render;
pub mod segments;
pub mod sys;
pub mod theme;
pub mod width;
pub mod z;
