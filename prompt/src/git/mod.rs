//! Native git reader: repository discovery, refs, objects, index and a minimal `git status`.
//!
//! Nothing here spawns `git`. Limits (documented in `docs/PROMPT.md`): no reftable, no sparse or split
//! index, submodules are not inspected, renames are reported as add + delete, `.gitattributes` filters
//! are ignored (only `core.autocrlf` is honoured when comparing file contents).

pub mod config;
pub mod ignore;
pub mod index;
pub mod inflate;
pub mod odb;
pub mod refs;
pub mod repo;
pub mod revwalk;
pub mod sha1;
pub mod status;

pub use repo::Repo;
pub use status::{status, Counts, GitStatus, HeadInfo, Options, State};

/// A 20-byte SHA-1 object id.
pub type Oid = [u8; 20];

/// Lowercase hex of arbitrary bytes.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 15) as usize] as char);
    }
    s
}

/// Parses 40 hex digits.
pub fn parse_oid(s: &str) -> Option<Oid> {
    let b = s.as_bytes();
    if b.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (i, pair) in b.chunks_exact(2).enumerate() {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out[i] = (hi * 16 + lo) as u8;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let oid = parse_oid("ce013625030ba8dba906f756967f9e9ca394464a").unwrap();
        assert_eq!(hex(&oid), "ce013625030ba8dba906f756967f9e9ca394464a");
        assert!(parse_oid("zz").is_none());
        assert!(parse_oid(&"g".repeat(40)).is_none());
    }
}
