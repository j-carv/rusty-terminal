//! Build script of `rusty_mods.dll`: the same Unicode width tables as `rterm` (`build/unicode.rs`
//! at the repository root), since `src/core` is compiled here too. It takes no resources.

#[path = "../build/unicode.rs"]
mod unicode;

use std::env;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo = manifest
        .parent()
        .expect("the repository root")
        .to_path_buf();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build/unicode.rs");
    unicode::generate(&repo, &out);
}
