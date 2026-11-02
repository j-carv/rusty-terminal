//! Read-only object database: loose objects, packfiles (idx v2, OFS/REF deltas) and alternates.

use super::inflate::{zlib_decompress, InflateError};
use super::{Oid, Repo};
use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Object type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A commit.
    Commit,
    /// A tree (directory listing).
    Tree,
    /// A file's contents.
    Blob,
    /// An annotated tag.
    Tag,
}

/// A decoded object.
#[derive(Debug)]
pub struct Object {
    /// Type.
    pub kind: Kind,
    /// Raw contents, without the loose-object header.
    pub data: Vec<u8>,
}

/// One entry of a tree object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// Octal mode (`0o40000` for directories, `0o160000` for submodules).
    pub mode: u32,
    /// File name.
    pub name: Vec<u8>,
    /// Object id.
    pub oid: Oid,
}

impl TreeEntry {
    /// True for sub-directories.
    pub fn is_dir(&self) -> bool {
        self.mode == 0o40000
    }
}

/// Parses a tree object's raw contents.
pub fn parse_tree(data: &[u8]) -> Vec<TreeEntry> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let Some(sp) = data[i..].iter().position(|&b| b == b' ') else {
            break;
        };
        let mode = data[i..i + sp]
            .iter()
            .fold(0u32, |m, &d| m * 8 + u32::from(d.wrapping_sub(b'0')));
        i += sp + 1;
        let Some(nul) = data[i..].iter().position(|&b| b == 0) else {
            break;
        };
        let name = data[i..i + nul].to_vec();
        i += nul + 1;
        let Some(raw) = data.get(i..i + 20) else {
            break;
        };
        let mut oid = [0u8; 20];
        oid.copy_from_slice(raw);
        i += 20;
        out.push(TreeEntry { mode, name, oid });
    }
    out
}

/// The interesting fields of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Root tree.
    pub tree: Oid,
    /// Parent commits.
    pub parents: Vec<Oid>,
    /// Committer timestamp (seconds since the epoch).
    pub time: i64,
}

/// Parses a commit object's raw contents.
pub fn parse_commit(data: &[u8]) -> Option<Commit> {
    let text = String::from_utf8_lossy(data);
    let mut tree = None;
    let mut parents = Vec::new();
    let mut time = 0;
    for line in text.lines() {
        if line.is_empty() {
            break;
        }
        if let Some(t) = line.strip_prefix("tree ") {
            tree = super::parse_oid(t.trim());
        } else if let Some(p) = line.strip_prefix("parent ") {
            parents.extend(super::parse_oid(p.trim()));
        } else if let Some(c) = line.strip_prefix("committer ") {
            // `Name <mail> 1700000000 -0300`
            let mut it = c.rsplit(' ');
            let _tz = it.next();
            time = it.next().and_then(|t| t.parse().ok()).unwrap_or(0);
        }
    }
    Some(Commit {
        tree: tree?,
        parents,
        time,
    })
}

enum IdxSrc {
    Mem(Vec<u8>),
    File(File),
}

struct Pack {
    idx: RefCell<IdxSrc>,
    fanout: [u32; 256],
    count: u32,
    pack_path: PathBuf,
    file: RefCell<Option<File>>,
}

const IDX_MAGIC: [u8; 4] = [0xff, b't', b'O', b'c'];
const IDX_IN_MEMORY_LIMIT: u64 = 8 << 20;

fn read_file_at(f: &mut File, off: u64, n: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut buf = Vec::with_capacity(n);
    f.take(n as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

impl Pack {
    fn open(idx_path: &Path) -> Option<Pack> {
        let mut f = File::open(idx_path).ok()?;
        let len = f.metadata().ok()?.len();
        let head = read_file_at(&mut f, 0, 8 + 1024)?;
        if head.len() < 8 + 1024 || head[..4] != IDX_MAGIC || head[4..8] != [0, 0, 0, 2] {
            return None;
        }
        let mut fanout = [0u32; 256];
        for (i, c) in head[8..].chunks_exact(4).enumerate() {
            fanout[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        let src = if len <= IDX_IN_MEMORY_LIMIT {
            IdxSrc::Mem(fs::read(idx_path).ok()?)
        } else {
            IdxSrc::File(f)
        };
        Some(Pack {
            idx: RefCell::new(src),
            fanout,
            count: fanout[255],
            pack_path: idx_path.with_extension("pack"),
            file: RefCell::new(None),
        })
    }

    fn idx_bytes(&self, off: u64, n: usize) -> Option<Vec<u8>> {
        match &mut *self.idx.borrow_mut() {
            IdxSrc::Mem(m) => m.get(off as usize..off as usize + n).map(<[u8]>::to_vec),
            IdxSrc::File(f) => read_file_at(f, off, n),
        }
    }

    /// Offset of `oid` inside the pack, from the sorted SHA table.
    fn find(&self, oid: &Oid) -> Option<u64> {
        let first = oid[0] as usize;
        let mut lo = if first == 0 {
            0
        } else {
            self.fanout[first - 1]
        };
        let mut hi = self.fanout[first];
        let sha_base = 8 + 1024u64;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let probe = self.idx_bytes(sha_base + u64::from(mid) * 20, 20)?;
            match probe.as_slice().cmp(oid.as_slice()) {
                std::cmp::Ordering::Equal => return self.offset_of(mid),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    fn offset_of(&self, n: u32) -> Option<u64> {
        let total = u64::from(self.count);
        let table = 8 + 1024 + total * 24;
        let raw = self.idx_bytes(table + u64::from(n) * 4, 4)?;
        let v = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
        if v & 0x8000_0000 == 0 {
            return Some(u64::from(v));
        }
        let big = table + total * 4 + u64::from(v & 0x7fff_ffff) * 8;
        let raw = self.idx_bytes(big, 8)?;
        Some(u64::from_be_bytes(raw.try_into().ok()?))
    }

    fn pack_bytes(&self, off: u64, n: usize) -> Option<Vec<u8>> {
        let mut slot = self.file.borrow_mut();
        if slot.is_none() {
            *slot = Some(File::open(&self.pack_path).ok()?);
        }
        read_file_at(slot.as_mut()?, off, n)
    }
}

/// The object store of a repository.
pub struct Odb {
    dirs: Vec<PathBuf>,
    packs: RefCell<Option<Vec<Pack>>>,
}

const MAX_DELTA_DEPTH: u32 = 100;

impl Odb {
    /// Opens the store of `repo` (and its alternates).
    pub fn open(repo: &Repo) -> Odb {
        let main = repo.common_dir.join("objects");
        let mut dirs = vec![main.clone()];
        if let Ok(text) = fs::read_to_string(main.join("info").join("alternates")) {
            for line in text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
            {
                let p = Path::new(line);
                dirs.push(if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    main.join(p)
                });
            }
        }
        Odb {
            dirs,
            packs: RefCell::new(None),
        }
    }

    /// Reads and decodes an object, from loose files first and then from packs.
    pub fn read(&self, oid: &Oid) -> Option<Object> {
        self.read_depth(oid, 0)
    }

    fn read_depth(&self, oid: &Oid, depth: u32) -> Option<Object> {
        if let Some(obj) = self.read_loose(oid) {
            return Some(obj);
        }
        self.ensure_packs();
        let packs = self.packs.borrow();
        for pack in packs.as_ref()? {
            if let Some(off) = pack.find(oid) {
                let (kind, data) = read_packed(self, pack, off, depth)?;
                return Some(Object { kind, data });
            }
        }
        None
    }

    fn read_loose(&self, oid: &Oid) -> Option<Object> {
        let hex = super::hex(oid);
        for dir in &self.dirs {
            let Ok(raw) = fs::read(dir.join(&hex[..2]).join(&hex[2..])) else {
                continue;
            };
            let data = zlib_decompress(&raw, raw.len() * 3).ok()?;
            let nul = data.iter().position(|&b| b == 0)?;
            let kind = match data[..nul].split(|&b| b == b' ').next()? {
                b"commit" => Kind::Commit,
                b"tree" => Kind::Tree,
                b"blob" => Kind::Blob,
                b"tag" => Kind::Tag,
                _ => return None,
            };
            return Some(Object {
                kind,
                data: data[nul + 1..].to_vec(),
            });
        }
        None
    }

    fn ensure_packs(&self) {
        let mut slot = self.packs.borrow_mut();
        if slot.is_some() {
            return;
        }
        let mut packs = Vec::new();
        for dir in &self.dirs {
            let Ok(rd) = fs::read_dir(dir.join("pack")) else {
                continue;
            };
            let mut idxs: Vec<PathBuf> = rd
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "idx"))
                .collect();
            idxs.sort();
            packs.extend(idxs.iter().filter_map(|p| Pack::open(p)));
        }
        *slot = Some(packs);
    }
}

/// Decodes the object at `off` in `pack`, resolving deltas.
fn read_packed(odb: &Odb, pack: &Pack, off: u64, depth: u32) -> Option<(Kind, Vec<u8>)> {
    if depth > MAX_DELTA_DEPTH {
        return None;
    }
    let head = pack.pack_bytes(off, 64)?;
    let mut i = 0;
    let first = *head.first()?;
    let ty = (first >> 4) & 7;
    let mut size = u64::from(first & 15);
    let mut shift = 4;
    let mut byte = first;
    while byte & 0x80 != 0 {
        i += 1;
        byte = *head.get(i)?;
        size |= u64::from(byte & 0x7f) << shift;
        shift += 7;
    }
    i += 1;
    match ty {
        1..=4 => {
            let kind = [Kind::Commit, Kind::Tree, Kind::Blob, Kind::Tag][ty as usize - 1];
            Some((kind, inflate_at(pack, off + i as u64, size as usize)?))
        }
        6 => {
            let mut b = *head.get(i)?;
            i += 1;
            let mut back = u64::from(b & 0x7f);
            while b & 0x80 != 0 {
                b = *head.get(i)?;
                i += 1;
                back = ((back + 1) << 7) | u64::from(b & 0x7f);
            }
            let (kind, base) = read_packed(odb, pack, off.checked_sub(back)?, depth + 1)?;
            let delta = inflate_at(pack, off + i as u64, size as usize)?;
            Some((kind, apply_delta(&base, &delta)?))
        }
        7 => {
            let mut base_oid = [0u8; 20];
            base_oid.copy_from_slice(head.get(i..i + 20)?);
            let base = odb.read_depth(&base_oid, depth + 1)?;
            let delta = inflate_at(pack, off + i as u64 + 20, size as usize)?;
            Some((base.kind, apply_delta(&base.data, &delta)?))
        }
        _ => None,
    }
}

/// Inflates the zlib stream at `pos`, growing the read window until the stream is complete.
fn inflate_at(pack: &Pack, pos: u64, size: usize) -> Option<Vec<u8>> {
    let mut want = size + size / 8 + 256;
    loop {
        let buf = pack.pack_bytes(pos, want)?;
        match zlib_decompress(&buf, size) {
            Ok(v) if v.len() == size => return Some(v),
            Ok(_) | Err(InflateError::Corrupt) => return None,
            Err(InflateError::Truncated) if buf.len() == want => want *= 2,
            Err(InflateError::Truncated) => return None,
        }
    }
}

fn delta_varint(d: &[u8], i: &mut usize) -> Option<usize> {
    let mut v = 0usize;
    let mut shift = 0;
    loop {
        let b = *d.get(*i)?;
        *i += 1;
        v |= usize::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
    }
}

/// Applies a git delta (copy/insert instructions) to `base`.
pub fn apply_delta(base: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0;
    if delta_varint(delta, &mut i)? != base.len() {
        return None;
    }
    let out_len = delta_varint(delta, &mut i)?;
    let mut out = Vec::with_capacity(out_len);
    while i < delta.len() {
        let op = delta[i];
        i += 1;
        if op & 0x80 != 0 {
            let (mut off, mut len) = (0usize, 0usize);
            for bit in 0..4 {
                if op & (1 << bit) != 0 {
                    off |= usize::from(*delta.get(i)?) << (8 * bit);
                    i += 1;
                }
            }
            for bit in 0..3 {
                if op & (0x10 << bit) != 0 {
                    len |= usize::from(*delta.get(i)?) << (8 * bit);
                    i += 1;
                }
            }
            if len == 0 {
                len = 0x10000;
            }
            out.extend_from_slice(base.get(off..off.checked_add(len)?)?);
        } else if op != 0 {
            out.extend_from_slice(delta.get(i..i + op as usize)?);
            i += op as usize;
        } else {
            return None;
        }
    }
    (out.len() == out_len).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_copy_and_insert() {
        let base = b"hello world";
        // base size 11, result size 12: copy "hello " (off 0 len 6), insert "rust", copy "ld" (off 9 len 2)
        let delta = [11u8, 12, 0x90, 6, 4, b'r', b'u', b's', b't', 0x91, 9, 2];
        assert_eq!(apply_delta(base, &delta).unwrap(), b"hello rustld");
        assert!(apply_delta(b"short", &delta).is_none());
    }

    #[test]
    fn tree_and_commit_parsing() {
        let mut tree = Vec::new();
        tree.extend_from_slice(b"100644 a.txt\0");
        tree.extend_from_slice(&[1u8; 20]);
        tree.extend_from_slice(b"40000 sub\0");
        tree.extend_from_slice(&[2u8; 20]);
        let entries = parse_tree(&tree);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].mode, 0o100644);
        assert!(!entries[0].is_dir());
        assert!(entries[1].is_dir());
        assert_eq!(entries[1].name, b"sub");

        let commit = b"tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent 0123456789abcdef0123456789abcdef01234567\n\
            author A <a@b> 1700000000 -0300\ncommitter C <c@d> 1700000123 +0100\n\nmsg\n";
        let c = parse_commit(commit).unwrap();
        assert_eq!(c.parents.len(), 1);
        assert_eq!(c.time, 1_700_000_123);
    }
}
