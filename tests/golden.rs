//! Golden tests: `tests/golden/*.in` (escaped input bytes) against `*.out` (grid snapshot).
//! See `tests/golden/README.md` for the file formats. The grid comparison is completed in M2;
//! until then this harness validates that every case parses and has its `.out` file.

use std::fs;
use std::path::{Path, PathBuf};

/// Decodes the `.in` escape notation into raw bytes.
/// Lines starting with `#` are comments; real newlines in the file are not input.
fn unescape(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                continue;
            }
            match chars.next() {
                Some('e') => out.push(0x1B),
                Some('n') => out.push(b'\n'),
                Some('r') => out.push(b'\r'),
                Some('t') => out.push(b'\t'),
                Some('\\') => out.push(b'\\'),
                Some('x') => {
                    let hex: String = chars.by_ref().take(2).collect();
                    let byte = u8::from_str_radix(&hex, 16)
                        .ok()
                        .filter(|_| hex.len() == 2)
                        .ok_or_else(|| format!("bad hex escape: \\x{hex}"))?;
                    out.push(byte);
                }
                Some(other) => return Err(format!("unknown escape: \\{other}")),
                None => return Err("trailing backslash".to_string()),
            }
        }
    }
    Ok(out)
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
}

fn input_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(golden_dir())
        .expect("tests/golden must exist")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "in"))
        .collect();
    files.sort();
    files
}

#[test]
fn golden_cases() {
    for input in input_files() {
        let name = input.display();
        let text = fs::read_to_string(&input).unwrap_or_else(|e| panic!("{name}: {e}"));
        let bytes = unescape(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let expected = input.with_extension("out");
        assert!(expected.exists(), "{name}: missing {}", expected.display());
        // M2: feed `bytes` to the parser + handler and compare the grid snapshot.
        let _ = bytes;
    }
}

#[test]
fn unescape_notation() {
    assert_eq!(unescape("a\\e[0m").unwrap(), b"a\x1b[0m");
    assert_eq!(unescape("\\x1b\\x9B").unwrap(), [0x1B, 0x9B]);
    assert_eq!(unescape("x\\r\\n\\t\\\\").unwrap(), b"x\r\n\t\\");
    assert_eq!(unescape("# comment\nabc\ndef").unwrap(), b"abcdef");
    assert_eq!(unescape("\u{e9}").unwrap(), "\u{e9}".as_bytes());
}

#[test]
fn unescape_rejects_bad_input() {
    assert!(unescape("\\q").is_err());
    assert!(unescape("\\x1").is_err());
    assert!(unescape("\\xZZ").is_err());
    assert!(unescape("end\\").is_err());
}
