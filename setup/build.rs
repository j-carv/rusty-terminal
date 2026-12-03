//! Build script of `rusty-setup.exe`, no dependencies. Two jobs:
//!
//! 1. Puts the package the installer carries at `$OUT_DIR/payload.msi`: a copy of the file
//!    named by `RUSTY_SETUP_MSI`, or an empty file when that is not set (a plain
//!    `cargo build`), in which case the installer says it has nothing to install.
//! 2. On Windows targets, links the icon, the manifest and the version info, with the same
//!    resource writer as the terminal (`build/rsrc.rs` at the repository root).

#[path = "../build/rsrc.rs"]
mod rsrc;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo = manifest
        .parent()
        .expect("the repository root")
        .to_path_buf();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build/rsrc.rs");
    println!("cargo:rerun-if-env-changed=RUSTY_SETUP_MSI");
    // The version the window shows: the release's (with its alpha/beta/rc part) when the
    // build script of the release gives one, the crate's otherwise.
    println!("cargo:rerun-if-env-changed=RUSTY_SETUP_VERSION");
    let shown = env::var("RUSTY_SETUP_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=RUSTY_SETUP_SHOWN_VERSION={shown}");
    let payload = match env::var_os("RUSTY_SETUP_MSI") {
        Some(path) if !path.is_empty() => {
            println!("cargo:rerun-if-changed={}", Path::new(&path).display());
            fs::read(&path).unwrap_or_else(|e| panic!("RUSTY_SETUP_MSI: {e}"))
        }
        _ => Vec::new(),
    };
    fs::write(out.join("payload.msi"), payload).expect("write the payload");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resources(&repo, &out);
    }
}

fn embed_resources(repo: &Path, out: &Path) {
    for f in ["res/rterm-forged.ico", "res/rterm.manifest"] {
        println!("cargo:rerun-if-changed=../{f}");
    }
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let arch = rsrc::arch_for(&target_arch)
        .unwrap_or_else(|| panic!("no resource support for target arch {target_arch}"));
    let num = |name: &str| -> u16 { env::var(name).unwrap().parse().unwrap_or(0) };
    let version = [
        num("CARGO_PKG_VERSION_MAJOR"),
        num("CARGO_PKG_VERSION_MINOR"),
        num("CARGO_PKG_VERSION_PATCH"),
        0,
    ];
    let version_str = env::var("CARGO_PKG_VERSION").unwrap();
    let dotted = version.map(|n| n.to_string()).join(".");

    let mut res = rsrc::Resources::default();
    let ico = fs::read(repo.join("res/rterm-forged.ico")).expect("read res/rterm-forged.ico");
    res.add_icon(1, 1, &ico).expect("res/rterm-forged.ico");
    // The manifest matters here more than anywhere: it says "run as the user" (without it
    // Windows may ask for an administrator because of the word "setup" in the name) and
    // "aware of the DPI of each monitor".
    let manifest = fs::read_to_string(repo.join("res/rterm.manifest"))
        .expect("read res/rterm.manifest")
        .replace("@VERSION@", &dotted)
        .replace("Rusty.Terminal", "Rusty.Setup");
    res.add(rsrc::RT_MANIFEST, 1, manifest.into_bytes());
    res.add(
        rsrc::RT_VERSION,
        1,
        rsrc::version_info(
            version,
            &[
                ("FileDescription", "Rusty setup"),
                ("FileVersion", &version_str),
                ("InternalName", "rusty-setup"),
                ("OriginalFilename", "rusty-setup.exe"),
                ("ProductName", "Rusty"),
                ("ProductVersion", &version_str),
            ],
        ),
    );
    let ext = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        "obj"
    } else {
        "o"
    };
    let obj = out.join(format!("rusty_setup_res.{ext}"));
    fs::write(&obj, res.to_coff(&arch)).expect("write resource object");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
