//! Build script, no dependencies. On Windows targets it compiles the icon, the manifest
//! (UTF-8 active code page) and the version resource into a COFF object with a `.rsrc` section,
//! reusing the root project's resource compiler (`../build/rsrc.rs`, read-only), and links it
//! into the binary only.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../build/rsrc.rs"]
mod rsrc;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build/rsrc.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        embed_resources(&manifest, &out);
    }
}

fn embed_resources(manifest_dir: &Path, out: &Path) {
    for f in [
        "../res/rterm-rusted.ico",
        "res/rusty-utils.manifest",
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
    let ico =
        fs::read(manifest_dir.join("../res/rterm-rusted.ico")).expect("read res/rterm-rusted.ico");
    // The default (rusted) icon only: group 1, RT_ICON ids from 1.
    res.add_icon(1, 1, &ico).expect("res/rterm-rusted.ico");
    let manifest = fs::read_to_string(manifest_dir.join("res/rusty-utils.manifest"))
        .expect("read manifest")
        .replace("@VERSION@", &dotted);
    res.add(rsrc::RT_MANIFEST, 1, manifest.into_bytes());
    res.add(
        rsrc::RT_VERSION,
        1,
        rsrc::version_info(
            version,
            &[
                ("FileDescription", "Rusty Unix utilities"),
                ("FileVersion", &version_str),
                ("InternalName", "rusty-utils"),
                ("OriginalFilename", "rusty-utils.exe"),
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
    let obj = out.join(format!("rusty_utils_res.{ext}"));
    fs::write(&obj, res.to_coff(&arch)).expect("write resource object");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
