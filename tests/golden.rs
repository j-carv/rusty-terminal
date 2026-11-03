//! Golden tests: `tests/golden/*.in` (escaped input bytes) against `*.out` (grid snapshot).
//! See `tests/golden/README.md` for the file formats.
//!
//! Every case is run twice, fed whole and fed one byte at a time, and both snapshots must
//! match the `.out` file; the grid invariants are checked as well.
//! `UPDATE_GOLDEN=1 cargo test --test golden` rewrites the `.out` files: review the diff
//! by hand, since the files must encode the correct (xterm) behavior.

use std::fs;
use std::path::{Path, PathBuf};

use rterm::core::vt::Terminal;

const DEFAULT_SIZE: (usize, usize) = (80, 24);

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

/// Settings taken from `# key value` comment lines of an `.in` file.
struct Directives {
    size: (usize, usize),
    scrollback: Option<usize>,
    /// Resizes applied in order after the whole input was processed.
    resizes: Vec<(usize, usize)>,
}

fn parse_size(text: &str) -> Result<(usize, usize), String> {
    let (c, r) = text
        .split_once('x')
        .ok_or_else(|| format!("bad size {text:?}"))?;
    let num = |s: &str| s.trim().parse::<usize>().map_err(|e| format!("{s:?}: {e}"));
    Ok((num(c)?, num(r)?))
}

fn directives(text: &str) -> Result<Directives, String> {
    let mut d = Directives {
        size: DEFAULT_SIZE,
        scrollback: None,
        resizes: Vec::new(),
    };
    for line in text.lines().filter_map(|l| l.strip_prefix('#')) {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("size"), Some(v)) => d.size = parse_size(v)?,
            (Some("scrollback"), Some(v)) => {
                d.scrollback = Some(v.parse().map_err(|_| "bad scrollback")?)
            }
            (Some("resize"), Some(v)) => d.resizes.push(parse_size(v)?),
            _ => {}
        }
    }
    Ok(d)
}

/// Runs a case; `chunk` is the number of bytes fed per call.
fn render(bytes: &[u8], d: &Directives, chunk: usize) -> Result<String, String> {
    let mut term = Terminal::new(d.size.0, d.size.1);
    if let Some(limit) = d.scrollback {
        term.grid.set_scrollback_limit(limit);
    }
    for part in bytes.chunks(chunk.max(1)) {
        term.feed(part);
    }
    for &(c, r) in &d.resizes {
        term.resize(c, r);
        term.grid.check_invariants()?;
    }
    term.grid.check_invariants()?;
    Ok(term.grid.snapshot())
}

fn run_case(input: &Path, update: bool) -> Result<(), String> {
    let text = fs::read_to_string(input).map_err(|e| e.to_string())?;
    let bytes = unescape(&text)?;
    let d = directives(&text)?;
    let whole = render(&bytes, &d, usize::MAX)?;
    let split = render(&bytes, &d, 1)?;
    if whole != split {
        return Err(format!(
            "output depends on chunking\n--- whole\n{whole}--- byte by byte\n{split}"
        ));
    }
    let expected_path = input.with_extension("out");
    if update {
        fs::write(&expected_path, &whole).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let expected = fs::read_to_string(&expected_path).map_err(|e| {
        format!(
            "{}: {e} (run with UPDATE_GOLDEN=1 to create it)",
            expected_path.display()
        )
    })?;
    if expected != whole {
        return Err(format!("--- expected\n{expected}--- actual\n{whole}"));
    }
    Ok(())
}

#[test]
fn golden_cases() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some_and(|v| v != "0");
    let inputs = input_files();
    assert!(!inputs.is_empty(), "no golden cases found");
    let failures: Vec<String> = inputs
        .iter()
        .filter_map(|input| {
            let name = input.file_name().unwrap().to_string_lossy().into_owned();
            run_case(input, update)
                .err()
                .map(|e| format!("== {name}\n{e}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} golden case(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_out_file_has_an_input() {
    let dir = golden_dir();
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "out") {
            assert!(
                path.with_extension("in").exists(),
                "orphan {}",
                path.display()
            );
        }
    }
}

#[test]
fn directive_parsing() {
    let d = directives("# size 10x4\n# scrollback 5\n# resize 3x2\n# just a note\nabc").unwrap();
    assert_eq!(d.size, (10, 4));
    assert_eq!(d.scrollback, Some(5));
    assert_eq!(d.resizes, vec![(3, 2)]);
    assert_eq!(directives("abc").unwrap().size, DEFAULT_SIZE);
    assert!(directives("# size bogus").is_err());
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

/// Os fixtures sao lidos como texto e comparados byte a byte. Um checkout com CRLF (Windows com
/// core.autocrlf=true, o padrao do runner) quebraria cada `.out`: o `.gitattributes` da raiz forca
/// `eol=lf`. Este teste diz o arquivo exato quando isso falha.
#[test]
fn fixtures_have_lf_line_endings() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in [
        "tests/golden",
        "tests/golden_settings",
        "tests/golden_modal",
        "data",
    ] {
        files.extend(regular_files(&root.join(dir)));
    }
    files.push(root.join("config.example.ini"));
    files.push(root.join("res").join("rterm.manifest"));
    let with_cr: Vec<String> = files
        .iter()
        .filter(|p| fs::read(p).is_ok_and(|bytes| bytes.contains(&b'\r')))
        .map(|p| p.strip_prefix(root).unwrap_or(p).display().to_string())
        .collect();
    assert!(
        with_cr.is_empty(),
        "{} fixture(s) com CRLF (o checkout converteu as quebras de linha; ver .gitattributes), ex.: {:?}",
        with_cr.len(),
        with_cr.iter().take(10).collect::<Vec<_>>()
    );
}

fn regular_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        panic!("{} must exist", dir.display());
    };
    entries
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.is_file())
        .collect()
}
