//! Generates the display-width tables from the Unicode data vendored in `../data` (same files the
//! terminal uses), so the prompt and the terminal agree on how wide a character is.
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let data = Path::new(&manifest).join("..").join("data");
    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("width_tables.rs");

    let mut wide = ranges(&data.join("EastAsianWidth.txt"), |p| p == "W" || p == "F");
    wide.extend(ranges(&data.join("emoji-data.txt"), |p| {
        p == "Emoji_Presentation"
    }));
    let zero = ranges(&data.join("DerivedGeneralCategory.txt"), |p| {
        matches!(p, "Mn" | "Me" | "Cf")
    });

    let mut src = String::new();
    emit(&mut src, "WIDE", merge(wide));
    emit(&mut src, "ZERO", merge(zero));
    fs::write(out, src).expect("write width_tables.rs");
}

/// Ranges of the lines whose property field satisfies `keep`.
fn ranges(path: &Path, keep: impl Fn(&str) -> bool) -> Vec<(u32, u32)> {
    println!("cargo:rerun-if-changed={}", path.display());
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut fields = line.split(';');
        let (Some(range), Some(prop)) = (fields.next(), fields.next()) else {
            continue;
        };
        if !keep(prop.trim()) {
            continue;
        }
        let range = range.trim();
        let (lo, hi) = range.split_once("..").unwrap_or((range, range));
        let parse = |s: &str| u32::from_str_radix(s, 16).expect("hex code point");
        out.push((parse(lo), parse(hi)));
    }
    out
}

/// Sorts and joins overlapping or adjacent ranges.
fn merge(mut v: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    v.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (lo, hi) in v {
        match out.last_mut() {
            Some(last) if lo <= last.1 + 1 => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

fn emit(src: &mut String, name: &str, r: Vec<(u32, u32)>) {
    let _ = writeln!(
        src,
        "pub(crate) static {name}: [(u32, u32); {}] = [",
        r.len()
    );
    for (lo, hi) in r {
        let _ = writeln!(src, "    (0x{lo:X}, 0x{hi:X}),");
    }
    src.push_str("];\n");
}
