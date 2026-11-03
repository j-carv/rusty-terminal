//! Build script, no dependencies. Two jobs:
//!
//! 1. Generates `$OUT_DIR/width_table.rs` from the vendored Unicode 16.0.0 data files in `data/`.
//! 2. On Windows targets, compiles `res/` (two icons, manifest, version info) into a COFF object with
//!    a `.rsrc` section (`build/rsrc.rs`) and hands it to the linker for the binary only. This
//!    needs neither `windres` nor `rc.exe`, so it works with GNU ld and with MSVC `link.exe`.
//!
//! Unicode tables:
//!
//! Two sorted, merged range tables are produced:
//! - `ZERO_WIDTH`: Mn, Me, Cf (except U+00AD), U+200B..U+200F, U+1160..U+11FF.
//! - `WIDE`: East Asian Width W/F plus Emoji_Presentation chars that are also
//!   Extended_Pictographic, minus anything already zero width.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "build/rsrc.rs"]
mod rsrc;
#[path = "build/unicode.rs"]
mod unicode;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/rsrc.rs");
    println!("cargo:rerun-if-changed=build/unicode.rs");
    unicode::generate(&manifest, &out);

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resources(&manifest, &out);
    }
}

/// Builds `$OUT_DIR/rterm_res.{o,obj}` from `res/` and links it into the binaries.
fn embed_resources(manifest_dir: &Path, out: &Path) {
    for f in [
        "res/rterm-rusted.ico",
        "res/rterm-forged.ico",
        "res/rterm.manifest",
        "Cargo.toml",
    ] {
        println!("cargo:rerun-if-changed={f}");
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
    // Group id 1 (RT_ICON 1..=6) is the default "rusted" icon: the lowest group icon is the one
    // Explorer shows for the executable, and `LoadIconW(hinstance, MAKEINTRESOURCE(1))` finds it
    // for the window class. Group id 2 (RT_ICON 7..=12) is the "forged" alternative.
    for (group, first, file) in [(1, 1, "rterm-rusted.ico"), (2, 7, "rterm-forged.ico")] {
        let path = format!("res/{file}");
        let ico = fs::read(manifest_dir.join(&path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        res.add_icon(group, first, &ico)
            .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    let manifest = fs::read_to_string(manifest_dir.join("res/rterm.manifest"))
        .expect("read res/rterm.manifest")
        .replace("@VERSION@", &dotted);
    // Id 1 (CREATEPROCESS_MANIFEST_RESOURCE_ID) is the manifest of an executable.
    res.add(rsrc::RT_MANIFEST, 1, manifest.into_bytes());
    res.add(
        rsrc::RT_VERSION,
        1,
        rsrc::version_info(
            version,
            &[
                ("FileDescription", "Rusty terminal"),
                ("FileVersion", &version_str),
                ("InternalName", "rterm"),
                ("OriginalFilename", "rterm.exe"),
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
    let obj = out.join(format!("rterm_res.{ext}"));
    fs::write(&obj, res.to_coff(&arch)).expect("write resource object");
    // Bins only: the library and the test executables do not need (or want) the resources.
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
