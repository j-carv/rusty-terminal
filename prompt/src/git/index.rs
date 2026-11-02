//! Parser for the git index (`.git/index`, versions 2, 3 and 4) and its cache-tree extension.

use super::Oid;
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::time::SystemTime;

/// Why the index could not be used.
#[derive(Debug, PartialEq, Eq)]
pub enum IndexError {
    /// No index file (fresh `git init`) or unreadable.
    Missing,
    /// Not a valid index.
    Corrupt,
    /// Valid but uses a feature this reader does not handle (sparse index, split index, version).
    Unsupported(&'static str),
}

/// One index entry. The path lives in [`Index::path`].
#[derive(Debug, Clone)]
pub struct Entry {
    path_start: u32,
    path_len: u32,
    /// File mode (`0o100644`, `0o100755`, `0o120000`, `0o160000`).
    pub mode: u32,
    /// Blob id.
    pub oid: Oid,
    /// Modification time, seconds.
    pub mtime_s: u32,
    /// Modification time, nanoseconds.
    pub mtime_ns: u32,
    /// File size (low 32 bits).
    pub size: u32,
    /// Merge stage: 0 normally, 1 to 3 while conflicted.
    pub stage: u8,
    /// `assume-unchanged` bit.
    pub assume_valid: bool,
    /// `skip-worktree` bit.
    pub skip_worktree: bool,
    /// `git add -N` placeholder.
    pub intent_to_add: bool,
}

/// A node of the cache-tree extension: directories whose tree id is known to match the index.
#[derive(Debug, Default, Clone)]
pub struct CacheTree {
    /// Directory name (empty for the root).
    pub name: Vec<u8>,
    /// Number of index entries below, or -1 when invalidated.
    pub entries: i32,
    /// Tree id when valid.
    pub oid: Option<Oid>,
    /// Sub-directories.
    pub children: Vec<CacheTree>,
}

impl CacheTree {
    /// The child directory called `name`.
    pub fn child(&self, name: &[u8]) -> Option<&CacheTree> {
        self.children.iter().find(|c| c.name == name)
    }
}

/// A directory entry or sub-directory seen from a directory of the index.
#[derive(Debug)]
pub struct Child<'a> {
    /// Name of the file or directory.
    pub name: &'a [u8],
    /// True when this is a directory (entries share `name/`).
    pub is_dir: bool,
    /// Entries of the group (one for a file, or one per stage while conflicted).
    pub range: Range<usize>,
}

/// A parsed index.
#[derive(Debug)]
pub struct Index {
    /// Format version (2, 3 or 4).
    pub version: u32,
    paths: Vec<u8>,
    /// Entries sorted by path, then stage.
    pub entries: Vec<Entry>,
    /// Cache tree, when the index carries a usable one.
    pub cache_tree: Option<CacheTree>,
    /// Modification time of the index file (for racy-timestamp detection).
    pub mtime: Option<SystemTime>,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl Index {
    /// An index with no entries (a repository that never staged anything).
    pub fn empty() -> Index {
        Index {
            version: 2,
            paths: Vec::new(),
            entries: Vec::new(),
            cache_tree: None,
            mtime: None,
        }
    }

    /// Path of an entry, with `/` separators.
    pub fn path(&self, e: &Entry) -> &[u8] {
        &self.paths[e.path_start as usize..(e.path_start + e.path_len) as usize]
    }

    /// Reads and parses the index file.
    pub fn read(path: &Path) -> Result<Index, IndexError> {
        let data = fs::read(path).map_err(|_| IndexError::Missing)?;
        let mtime = fs::metadata(path).and_then(|m| m.modified()).ok();
        let mut ix = Index::parse(&data)?;
        ix.mtime = mtime;
        Ok(ix)
    }

    /// Parses index bytes.
    pub fn parse(data: &[u8]) -> Result<Index, IndexError> {
        if data.len() < 12 + 20 || &data[..4] != b"DIRC" {
            return Err(IndexError::Corrupt);
        }
        let version = be32(data, 4).ok_or(IndexError::Corrupt)?;
        if !(2..=4).contains(&version) {
            return Err(IndexError::Unsupported("index version"));
        }
        let count = be32(data, 8).ok_or(IndexError::Corrupt)? as usize;
        let end = data.len() - 20;
        let mut ix = Index {
            version,
            paths: Vec::with_capacity(count * 32),
            entries: Vec::with_capacity(count),
            cache_tree: None,
            mtime: None,
        };
        let mut pos = 12;
        let mut prev: Vec<u8> = Vec::new();
        for _ in 0..count {
            pos = ix.parse_entry(data, pos, end, &mut prev)?;
        }
        ix.parse_extensions(data, pos, end)?;
        Ok(ix)
    }

    fn parse_entry(
        &mut self,
        d: &[u8],
        at: usize,
        end: usize,
        prev: &mut Vec<u8>,
    ) -> Result<usize, IndexError> {
        let bad = IndexError::Corrupt;
        if at + 62 > end {
            return Err(bad);
        }
        let flags = u16::from_be_bytes([d[at + 60], d[at + 61]]);
        let mut name_at = at + 62;
        let mut ext = 0u16;
        if version_has_ext(self.version) && flags & 0x4000 != 0 {
            ext = u16::from_be_bytes([
                *d.get(name_at).ok_or(IndexError::Corrupt)?,
                *d.get(name_at + 1).ok_or(IndexError::Corrupt)?,
            ]);
            name_at += 2;
        }
        let mut oid = [0u8; 20];
        oid.copy_from_slice(&d[at + 40..at + 60]);
        let field = |off: usize| {
            u32::from_be_bytes([
                d[at + off],
                d[at + off + 1],
                d[at + off + 2],
                d[at + off + 3],
            ])
        };
        let next = if self.version == 4 {
            let (strip, used) = read_offset_varint(&d[name_at..end]).ok_or(IndexError::Corrupt)?;
            let suffix_at = name_at + used;
            let nul = d[suffix_at..end]
                .iter()
                .position(|&b| b == 0)
                .ok_or(IndexError::Corrupt)?;
            prev.truncate(prev.len().checked_sub(strip).ok_or(IndexError::Corrupt)?);
            prev.extend_from_slice(&d[suffix_at..suffix_at + nul]);
            suffix_at + nul + 1
        } else {
            let nul = d[name_at..end]
                .iter()
                .position(|&b| b == 0)
                .ok_or(IndexError::Corrupt)?;
            prev.clear();
            prev.extend_from_slice(&d[name_at..name_at + nul]);
            // The entry is padded with 1 to 8 NULs so that its length is a multiple of 8.
            at + (((name_at - at) + nul + 8) & !7)
        };
        let path_start = self.paths.len() as u32;
        self.paths.extend_from_slice(prev);
        let mode = field(24);
        if mode == 0o40000 {
            return Err(IndexError::Unsupported("sparse directory entry"));
        }
        self.entries.push(Entry {
            path_start,
            path_len: prev.len() as u32,
            mode,
            oid,
            mtime_s: field(8),
            mtime_ns: field(12),
            size: field(36),
            stage: ((flags >> 12) & 3) as u8,
            assume_valid: flags & 0x8000 != 0,
            skip_worktree: ext & 0x4000 != 0,
            intent_to_add: ext & 0x2000 != 0,
        });
        Ok(next)
    }

    fn parse_extensions(&mut self, d: &[u8], mut pos: usize, end: usize) -> Result<(), IndexError> {
        while pos + 8 <= end {
            let sig = &d[pos..pos + 4];
            let size = be32(d, pos + 4).ok_or(IndexError::Corrupt)? as usize;
            let body = d.get(pos + 8..pos + 8 + size).ok_or(IndexError::Corrupt)?;
            match sig {
                b"TREE" => self.cache_tree = parse_cache_tree(body),
                b"sdir" => return Err(IndexError::Unsupported("sparse index")),
                b"link" => return Err(IndexError::Unsupported("split index")),
                _ => {}
            }
            pos += 8 + size;
        }
        Ok(())
    }

    /// Groups the entries of `range` (all below `prefix`, which is empty or ends with `/`) by their
    /// next path component.
    pub fn children(&self, prefix: &[u8], range: Range<usize>) -> Vec<Child<'_>> {
        let mut out: Vec<Child<'_>> = Vec::new();
        for i in range {
            let path = self.path(&self.entries[i]);
            let rest = &path[prefix.len()..];
            let (name, is_dir) = match rest.iter().position(|&b| b == b'/') {
                Some(p) => (&rest[..p], true),
                None => (rest, false),
            };
            match out.last_mut() {
                Some(last) if last.name == name && last.is_dir == is_dir => last.range.end = i + 1,
                _ => out.push(Child {
                    name,
                    is_dir,
                    range: i..i + 1,
                }),
            }
        }
        out
    }
}

fn version_has_ext(version: u32) -> bool {
    version >= 3
}

/// The offset-style varint of index v4 (and OFS_DELTA): returns `(value, bytes used)`.
fn read_offset_varint(b: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    let mut c = *b.first()?;
    i += 1;
    let mut v = usize::from(c & 0x7f);
    while c & 0x80 != 0 {
        c = *b.get(i)?;
        i += 1;
        v = ((v + 1) << 7) | usize::from(c & 0x7f);
    }
    Some((v, i))
}

fn parse_cache_tree(body: &[u8]) -> Option<CacheTree> {
    let mut pos = 0;
    parse_cache_node(body, &mut pos)
}

fn parse_cache_node(b: &[u8], pos: &mut usize) -> Option<CacheTree> {
    let nul = b.get(*pos..)?.iter().position(|&c| c == 0)?;
    let name = b[*pos..*pos + nul].to_vec();
    *pos += nul + 1;
    let nl = b.get(*pos..)?.iter().position(|&c| c == b'\n')?;
    let line = std::str::from_utf8(&b[*pos..*pos + nl]).ok()?;
    *pos += nl + 1;
    let (entries, subtrees) = line.split_once(' ')?;
    let entries: i32 = entries.parse().ok()?;
    let subtrees: usize = subtrees.parse().ok()?;
    let oid = if entries >= 0 {
        let mut o = [0u8; 20];
        o.copy_from_slice(b.get(*pos..*pos + 20)?);
        *pos += 20;
        Some(o)
    } else {
        None
    };
    let mut children = Vec::with_capacity(subtrees);
    for _ in 0..subtrees {
        children.push(parse_cache_node(b, pos)?);
    }
    Some(CacheTree {
        name,
        entries,
        oid,
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry_v2(path: &str, mode: u32, stage: u16, oid: u8) -> Vec<u8> {
        let mut e = Vec::new();
        for v in [1u32, 2, 3, 4, 5, 6, mode, 7, 8, 9] {
            e.extend_from_slice(&v.to_be_bytes());
        }
        e.extend_from_slice(&[oid; 20]);
        e.extend_from_slice(&((stage << 12) | path.len() as u16).to_be_bytes());
        e.extend_from_slice(path.as_bytes());
        e.push(0);
        while e.len() % 8 != 0 {
            e.push(0);
        }
        e
    }

    fn build(entries: &[Vec<u8>], ext: &[u8]) -> Vec<u8> {
        let mut d = b"DIRC".to_vec();
        d.extend_from_slice(&2u32.to_be_bytes());
        d.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for e in entries {
            d.extend_from_slice(e);
        }
        d.extend_from_slice(ext);
        d.extend_from_slice(&[0u8; 20]);
        d
    }

    #[test]
    fn parses_v2_entries_with_padding() {
        let d = build(
            &[
                entry_v2("a.txt", 0o100644, 0, 1),
                entry_v2("dir/b", 0o100755, 0, 2),
                entry_v2("dir/c", 0o100644, 2, 3),
            ],
            &[],
        );
        let ix = Index::parse(&d).unwrap();
        assert_eq!(ix.entries.len(), 3);
        assert_eq!(ix.path(&ix.entries[1]), b"dir/b");
        assert_eq!(ix.entries[1].mode, 0o100755);
        assert_eq!(ix.entries[2].stage, 2);
        assert_eq!(ix.entries[0].mtime_s, 3);
        assert_eq!(ix.entries[0].size, 9);
    }

    #[test]
    fn groups_children_by_component() {
        let d = build(
            &[
                entry_v2("a", 0o100644, 0, 1),
                entry_v2("a/x", 0o100644, 0, 1),
                entry_v2("d/e/f", 0o100644, 0, 1),
                entry_v2("d/g", 0o100644, 0, 1),
            ],
            &[],
        );
        let ix = Index::parse(&d).unwrap();
        let top = ix.children(b"", 0..4);
        let names: Vec<_> = top.iter().map(|c| (c.name, c.is_dir)).collect();
        assert_eq!(
            names,
            vec![(&b"a"[..], false), (&b"a"[..], true), (&b"d"[..], true)]
        );
        assert_eq!(top[2].range, 2..4);
        let inner = ix.children(b"d/", 2..4);
        assert_eq!(inner.len(), 2);
        assert!(inner[0].is_dir && !inner[1].is_dir);
    }

    #[test]
    fn cache_tree_extension() {
        let mut ext = Vec::new();
        let mut body = Vec::new();
        body.extend_from_slice(b"\x003 1\n");
        body.extend_from_slice(&[0xAA; 20]);
        body.extend_from_slice(b"sub\x002 0\n");
        body.extend_from_slice(&[0xBB; 20]);
        ext.extend_from_slice(b"TREE");
        ext.extend_from_slice(&(body.len() as u32).to_be_bytes());
        ext.extend_from_slice(&body);
        let ix = Index::parse(&build(&[entry_v2("a", 0o100644, 0, 1)], &ext)).unwrap();
        let ct = ix.cache_tree.unwrap();
        assert_eq!(ct.entries, 3);
        assert_eq!(ct.oid, Some([0xAA; 20]));
        assert_eq!(ct.child(b"sub").unwrap().oid, Some([0xBB; 20]));
    }

    #[test]
    fn invalidated_cache_tree_nodes_have_no_oid() {
        let mut body = Vec::new();
        body.extend_from_slice(b"\x00-1 1\n");
        body.extend_from_slice(b"d\x00-1 0\n");
        let ct = parse_cache_tree(&body).unwrap();
        assert_eq!(ct.oid, None);
        assert_eq!(ct.child(b"d").unwrap().entries, -1);
    }

    #[test]
    fn rejects_garbage_and_unsupported_extensions() {
        assert_eq!(Index::parse(b"nope").unwrap_err(), IndexError::Corrupt);
        let mut ext = b"sdir".to_vec();
        ext.extend_from_slice(&0u32.to_be_bytes());
        assert_eq!(
            Index::parse(&build(&[], &ext)).unwrap_err(),
            IndexError::Unsupported("sparse index")
        );
    }

    #[test]
    fn v4_prefix_compression() {
        // v4: strip count (varint) + suffix NUL, no padding.
        let mut d = b"DIRC".to_vec();
        d.extend_from_slice(&4u32.to_be_bytes());
        d.extend_from_slice(&2u32.to_be_bytes());
        for (strip, suffix) in [(0u8, "dir/one"), (3u8, "two")] {
            for v in [1u32, 2, 3, 4, 5, 6, 0o100644, 7, 8, 9] {
                d.extend_from_slice(&v.to_be_bytes());
            }
            d.extend_from_slice(&[9u8; 20]);
            d.extend_from_slice(&0u16.to_be_bytes());
            d.push(strip);
            d.extend_from_slice(suffix.as_bytes());
            d.push(0);
        }
        d.extend_from_slice(&[0u8; 20]);
        let ix = Index::parse(&d).unwrap();
        assert_eq!(ix.path(&ix.entries[0]), b"dir/one");
        assert_eq!(ix.path(&ix.entries[1]), b"dir/two");
    }
}
