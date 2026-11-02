//! Win32 resource compiler in ~250 lines, used by `build.rs` (and by `tests/resources.rs`,
//! which parses the object back). No `windres`/`rc.exe`, no crates.
//!
//! It turns a set of resources (icons, manifest, version info) into a COFF object file with a
//! single `.rsrc` section holding the PE resource directory tree. The linker then merges that
//! section into the executable's resource directory:
//! - GNU ld (`x86_64-pc-windows-gnu`) and MSVC `link.exe` both accept such an object as a plain
//!   input file (`cargo:rustc-link-arg-bins=<path>`); the Go toolchain's `.syso` resource files
//!   use this exact layout.
//! - Every `IMAGE_RESOURCE_DATA_ENTRY::OffsetToData` is an *RVA*, which is only known at link
//!   time. Each one therefore carries a relocation of the "address, 32-bit, image-base
//!   relative" kind (`ADDR32NB`) against the section symbol; the field itself holds the
//!   offset of the data inside the section (the relocation addend).
//!
//! Layout inside the section (all offsets relative to its start, everything 4-byte aligned):
//! root directory (types) -> one directory per type (names/ids) -> one directory per id
//! (languages) -> data entries (16 bytes each) -> the raw data blobs.

use std::collections::BTreeMap;

pub const RT_ICON: u16 = 3;
pub const RT_GROUP_ICON: u16 = 14;
pub const RT_VERSION: u16 = 16;
pub const RT_MANIFEST: u16 = 24;

/// Language of every resource: US English, like `rc.exe`'s default.
pub const LANG_EN_US: u16 = 0x0409;

/// COFF machine type and the relocation type meaning "32-bit RVA" for it.
pub struct Arch {
    pub machine: u16,
    pub reloc_rva32: u16,
}

/// Maps a Cargo `CARGO_CFG_TARGET_ARCH` value to its COFF constants.
pub fn arch_for(target_arch: &str) -> Option<Arch> {
    match target_arch {
        // IMAGE_FILE_MACHINE_AMD64 / IMAGE_REL_AMD64_ADDR32NB
        "x86_64" => Some(Arch {
            machine: 0x8664,
            reloc_rva32: 3,
        }),
        // IMAGE_FILE_MACHINE_ARM64 / IMAGE_REL_ARM64_ADDR32NB
        "aarch64" => Some(Arch {
            machine: 0xAA64,
            reloc_rva32: 2,
        }),
        // IMAGE_FILE_MACHINE_I386 / IMAGE_REL_I386_DIR32NB
        "x86" => Some(Arch {
            machine: 0x014C,
            reloc_rva32: 7,
        }),
        _ => None,
    }
}

/// A set of resources keyed by (type, id); all in [`LANG_EN_US`].
#[derive(Default)]
pub struct Resources {
    items: BTreeMap<u16, BTreeMap<u16, Vec<u8>>>,
}

fn put16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn align4(v: &mut Vec<u8>) {
    while v.len() & 3 != 0 {
        v.push(0);
    }
}

fn rd16(b: &[u8], at: usize) -> Result<u16, String> {
    let s = b.get(at..at + 2).ok_or("truncated icon file")?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn rd32(b: &[u8], at: usize) -> Result<u32, String> {
    let s = b.get(at..at + 4).ok_or("truncated icon file")?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

impl Resources {
    pub fn add(&mut self, ty: u16, id: u16, data: Vec<u8>) {
        self.items.entry(ty).or_default().insert(id, data);
    }

    /// Adds an `.ico` file as `RT_ICON` ids `first_icon_id..first_icon_id+N` plus one
    /// `RT_GROUP_ICON` with id `group_id`.
    /// The group directory is the ICONDIR with each 16-byte entry's file offset replaced by the
    /// 2-byte id of its `RT_ICON` resource (the 14-byte GRPICONDIRENTRY).
    pub fn add_icon(
        &mut self,
        group_id: u16,
        first_icon_id: u16,
        ico: &[u8],
    ) -> Result<(), String> {
        if rd16(ico, 0)? != 0 || rd16(ico, 2)? != 1 {
            return Err("not an .ico file".into());
        }
        let count = rd16(ico, 4)?;
        let mut group = Vec::new();
        put16(&mut group, 0);
        put16(&mut group, 1);
        put16(&mut group, count);
        for i in 0..count {
            let e = 6 + 16 * i as usize;
            let size = rd32(ico, e + 8)? as usize;
            let offset = rd32(ico, e + 12)? as usize;
            let image = ico
                .get(offset..offset + size)
                .ok_or("icon image out of range")?;
            let id = first_icon_id + i;
            self.add(RT_ICON, id, image.to_vec());
            group.extend_from_slice(&ico[e..e + 12]); // w, h, colors, reserved, planes, bits, size
            put16(&mut group, id);
        }
        self.add(RT_GROUP_ICON, group_id, group);
        Ok(())
    }

    /// Serializes everything as a COFF object file for `arch`.
    pub fn to_coff(&self, arch: &Arch) -> Vec<u8> {
        let (section, relocs) = self.section();
        let section_len = section.len() as u32;
        let mut obj = Vec::new();
        // IMAGE_FILE_HEADER (20 bytes): the symbol table follows the relocations.
        let raw_ptr = 20 + 40;
        let reloc_ptr = raw_ptr + section_len;
        let symtab_ptr = reloc_ptr + 10 * relocs.len() as u32;
        put16(&mut obj, arch.machine);
        put16(&mut obj, 1); // one section
        put32(&mut obj, 0); // timestamp 0: reproducible
        put32(&mut obj, symtab_ptr);
        put32(&mut obj, 2); // the section symbol and its auxiliary record
        put16(&mut obj, 0); // no optional header
        put16(&mut obj, 0); // characteristics
                            // IMAGE_SECTION_HEADER (40 bytes).
        obj.extend_from_slice(b".rsrc\0\0\0");
        put32(&mut obj, 0); // virtual size (unused in objects)
        put32(&mut obj, 0); // virtual address
        put32(&mut obj, section_len);
        put32(&mut obj, raw_ptr);
        put32(&mut obj, reloc_ptr);
        put32(&mut obj, 0); // line numbers
        put16(&mut obj, relocs.len() as u16);
        put16(&mut obj, 0);
        // CNT_INITIALIZED_DATA | ALIGN_4BYTES | MEM_READ
        put32(&mut obj, 0x4030_0040);
        obj.extend_from_slice(&section);
        // IMAGE_RELOCATION (10 bytes each): all against symbol 0, the section symbol.
        for at in &relocs {
            put32(&mut obj, *at);
            put32(&mut obj, 0);
            put16(&mut obj, arch.reloc_rva32);
        }
        // Symbol 0: static symbol `.rsrc` in section 1 ...
        obj.extend_from_slice(b".rsrc\0\0\0");
        put32(&mut obj, 0); // value
        put16(&mut obj, 1); // section number
        put16(&mut obj, 0); // type
        obj.push(3); // IMAGE_SYM_CLASS_STATIC
        obj.push(1); // one auxiliary record
                     // ... and its auxiliary section definition (18 bytes).
        put32(&mut obj, section_len);
        put16(&mut obj, relocs.len() as u16);
        put16(&mut obj, 0); // line numbers
        put32(&mut obj, 0); // checksum
        put16(&mut obj, 0); // associated section
        obj.extend_from_slice(&[0, 0, 0, 0]); // selection + padding
        put32(&mut obj, 4); // empty string table (just its own size)
        obj
    }

    /// The section contents and the offsets (inside it) that need an RVA relocation.
    fn section(&self) -> (Vec<u8>, Vec<u32>) {
        // Offsets are computed first because directories point forward.
        let leaves: Vec<(u16, u16, &Vec<u8>)> = self
            .items
            .iter()
            .flat_map(|(t, ids)| ids.iter().map(move |(i, d)| (*t, *i, d)))
            .collect();
        let mut off = 16 + 8 * self.items.len() as u32;
        let mut type_dir = Vec::new();
        for ids in self.items.values() {
            type_dir.push(off);
            off += 16 + 8 * ids.len() as u32;
        }
        let lang_dir_base = off;
        off += 24 * leaves.len() as u32; // directory (16) + one entry (8) per resource
        let entry_base = off;
        off += 16 * leaves.len() as u32;
        let mut data_off = Vec::new();
        for (_, _, d) in &leaves {
            data_off.push(off);
            off += (d.len() as u32 + 3) & !3;
        }

        let dir = |v: &mut Vec<u8>, n: usize| {
            put32(v, 0); // characteristics
            put32(v, 0); // timestamp
            put32(v, 0); // version
            put16(v, 0); // named entries
            put16(v, n as u16); // id entries
        };
        let mut v = Vec::new();
        dir(&mut v, self.items.len());
        for (k, ty) in self.items.keys().enumerate() {
            put32(&mut v, *ty as u32);
            put32(&mut v, 0x8000_0000 | type_dir[k]);
        }
        let mut leaf = 0u32;
        for ids in self.items.values() {
            dir(&mut v, ids.len());
            for id in ids.keys() {
                put32(&mut v, *id as u32);
                put32(&mut v, 0x8000_0000 | (lang_dir_base + 24 * leaf));
                leaf += 1;
            }
        }
        let mut relocs = Vec::new();
        for k in 0..leaves.len() as u32 {
            dir(&mut v, 1);
            put32(&mut v, LANG_EN_US as u32);
            put32(&mut v, entry_base + 16 * k); // leaf: high bit clear
            relocs.push(entry_base + 16 * k);
        }
        for (k, (_, _, d)) in leaves.iter().enumerate() {
            put32(&mut v, data_off[k]); // RVA of the data: relocated at link time
            put32(&mut v, d.len() as u32);
            put32(&mut v, 0); // code page
            put32(&mut v, 0); // reserved
        }
        for (_, _, d) in &leaves {
            v.extend_from_slice(d);
            align4(&mut v);
        }
        (v, relocs)
    }
}

// ---------------------------------------------------------------------------------------------
// VS_VERSIONINFO

/// One node of a version-info tree: header, key, optional value, children.
/// `text` selects wType 1 (value is UTF-16 text; `wValueLength` counts characters) over
/// wType 0 (binary; `wValueLength` counts bytes).
fn ver_node(key: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0, 0]; // wLength, patched below
    let value_len = if text { value.len() / 2 } else { value.len() };
    put16(&mut v, value_len as u16);
    put16(&mut v, text as u16);
    for c in key.encode_utf16().chain([0]) {
        put16(&mut v, c);
    }
    align4(&mut v);
    v.extend_from_slice(value);
    for c in children {
        align4(&mut v);
        v.extend_from_slice(c);
    }
    // wLength covers the node itself, not the padding that follows it.
    let len = v.len() as u16;
    v[..2].copy_from_slice(&len.to_le_bytes());
    v
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Builds an `RT_VERSION` resource: `VS_FIXEDFILEINFO` for `version` plus a `StringFileInfo`
/// table (US English, Unicode code page) with `strings`, and the matching `Translation`.
pub fn version_info(version: [u16; 4], strings: &[(&str, &str)]) -> Vec<u8> {
    let ms = (version[0] as u32) << 16 | version[1] as u32;
    let ls = (version[2] as u32) << 16 | version[3] as u32;
    let mut fixed = Vec::new();
    put32(&mut fixed, 0xFEEF_04BD); // signature
    put32(&mut fixed, 0x0001_0000); // struct version
    put32(&mut fixed, ms); // file version
    put32(&mut fixed, ls);
    put32(&mut fixed, ms); // product version
    put32(&mut fixed, ls);
    put32(&mut fixed, 0x3F); // file flags mask
    put32(&mut fixed, 0); // flags
    put32(&mut fixed, 0x0004_0004); // VOS_NT_WINDOWS32
    put32(&mut fixed, 1); // VFT_APP
    put32(&mut fixed, 0); // subtype
    put32(&mut fixed, 0); // date
    put32(&mut fixed, 0);
    let nodes: Vec<Vec<u8>> = strings
        .iter()
        .map(|(k, val)| ver_node(k, &utf16z(val), true, &[]))
        .collect();
    let table = ver_node("040904B0", &[], true, &nodes);
    let string_info = ver_node("StringFileInfo", &[], true, &[table]);
    let translation = ver_node("Translation", &0x04B0_0409u32.to_le_bytes(), false, &[]);
    let var_info = ver_node("VarFileInfo", &[], true, &[translation]);
    ver_node("VS_VERSION_INFO", &fixed, false, &[string_info, var_info])
}
