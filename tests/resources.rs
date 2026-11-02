//! Tests of the embedded Win32 resources (icon, manifest, version info).
//!
//! - The pure tests run everywhere: they build the COFF object exactly as `build.rs` does
//!   (`build/rsrc.rs` is included by path) and parse it back field by field.
//! - The `win` tests run on Windows targets (under Wine in `scripts/verify.sh`): they open the
//!   built `rterm.exe` with the real loader APIs and check what Windows itself sees.

#[allow(dead_code)]
#[path = "../build/rsrc.rs"]
mod rsrc;

const ICO: &[u8] = include_bytes!("../res/rterm-rusted.ico");
const ICO_FORGED: &[u8] = include_bytes!("../res/rterm-forged.ico");
const MANIFEST: &str = include_str!("../res/rterm.manifest");

fn rd16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn rd32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// One resource found by walking the directory tree of a `.rsrc` section.
struct Leaf {
    ty: u16,
    id: u16,
    lang: u16,
    /// Offset of the `IMAGE_RESOURCE_DATA_ENTRY` inside the section.
    entry: usize,
    /// `OffsetToData` as stored (section-relative until the linker applies the relocation).
    data: usize,
    size: usize,
}

/// `(name_or_id, offset_to_data, is_subdirectory)` of every entry of the directory at `at`.
fn dir_entries(sec: &[u8], at: usize) -> Vec<(u32, usize, bool)> {
    assert_eq!(rd16(sec, at + 12), 0, "no named entries expected");
    (0..rd16(sec, at + 14) as usize)
        .map(|i| {
            let e = at + 16 + 8 * i;
            let off = rd32(sec, e + 4);
            (rd32(sec, e), (off & 0x7FFF_FFFF) as usize, off >> 31 == 1)
        })
        .collect()
}

fn walk(sec: &[u8]) -> Vec<Leaf> {
    let mut out = Vec::new();
    for (ty, tdir, sub) in dir_entries(sec, 0) {
        assert!(sub);
        for (id, ldir, sub) in dir_entries(sec, tdir) {
            assert!(sub);
            for (lang, entry, sub) in dir_entries(sec, ldir) {
                assert!(!sub);
                out.push(Leaf {
                    ty: ty as u16,
                    id: id as u16,
                    lang: lang as u16,
                    entry,
                    data: rd32(sec, entry) as usize,
                    size: rd32(sec, entry + 4) as usize,
                });
            }
        }
    }
    out
}

fn sample() -> rsrc::Resources {
    let mut r = rsrc::Resources::default();
    r.add_icon(1, 1, ICO).unwrap();
    r.add_icon(2, 7, ICO_FORGED).unwrap();
    r.add(rsrc::RT_MANIFEST, 1, MANIFEST.as_bytes().to_vec());
    r.add(
        rsrc::RT_VERSION,
        1,
        rsrc::version_info(
            [1, 2, 3, 4],
            &[("ProductName", "Rusty"), ("FileVersion", "1.2.3")],
        ),
    );
    r
}

#[test]
fn coff_object_header_section_and_symbol_are_well_formed() {
    let arch = rsrc::arch_for("x86_64").unwrap();
    let obj = sample().to_coff(&arch);
    assert_eq!(rd16(&obj, 0), 0x8664);
    assert_eq!(rd16(&obj, 2), 1, "one section");
    let symtab = rd32(&obj, 8) as usize;
    assert_eq!(rd32(&obj, 12), 2, "section symbol + aux record");
    assert_eq!(&obj[20..28], b".rsrc\0\0\0");
    let (size, raw, relocs) = (
        rd32(&obj, 20 + 16),
        rd32(&obj, 20 + 20),
        rd32(&obj, 20 + 24),
    );
    let nrel = rd16(&obj, 20 + 32) as usize;
    assert_eq!(raw, 60);
    assert_eq!(relocs, raw + size);
    assert_eq!(symtab as u32, relocs + 10 * nrel as u32);
    // Symbol: name, value, section 1, static class, one aux record; then the string table.
    assert_eq!(&obj[symtab..symtab + 8], b".rsrc\0\0\0");
    assert_eq!(rd16(&obj, symtab + 12), 1);
    assert_eq!(obj[symtab + 16], 3);
    assert_eq!(obj[symtab + 17], 1);
    assert_eq!(rd32(&obj, symtab + 18), size, "aux record length");
    assert_eq!(
        rd16(&obj, symtab + 22) as usize,
        nrel,
        "aux record relocation count"
    );
    assert_eq!(obj.len(), symtab + 36 + 4);
    assert_eq!(rd32(&obj, symtab + 36), 4);
}

#[test]
fn every_data_entry_has_a_relocation_and_points_at_its_blob() {
    let arch = rsrc::arch_for("x86_64").unwrap();
    let obj = sample().to_coff(&arch);
    let size = rd32(&obj, 20 + 16) as usize;
    let sec = &obj[60..60 + size];
    let nrel = rd16(&obj, 20 + 32) as usize;
    let reloc_at = 60 + size;
    let leaves = walk(sec);
    // 2 x (6 icon images + 1 group) + manifest + version.
    assert_eq!(leaves.len(), 16);
    assert_eq!(nrel, leaves.len());
    for (i, leaf) in leaves.iter().enumerate() {
        assert_eq!(leaf.lang, 0x0409);
        let r = reloc_at + 10 * i;
        assert_eq!(
            rd32(&obj, r) as usize,
            leaf.entry,
            "relocation targets OffsetToData"
        );
        assert_eq!(rd32(&obj, r + 4), 0, "against the section symbol");
        assert_eq!(rd16(&obj, r + 8), 3, "IMAGE_REL_AMD64_ADDR32NB");
        assert_eq!(leaf.data % 4, 0);
        assert!(leaf.data + leaf.size <= sec.len());
    }
    let manifest = leaves.iter().find(|l| l.ty == rsrc::RT_MANIFEST).unwrap();
    assert_eq!(
        &sec[manifest.data..manifest.data + manifest.size],
        MANIFEST.as_bytes()
    );
}

#[test]
fn directory_is_sorted_by_type_then_id() {
    let arch = rsrc::arch_for("x86_64").unwrap();
    let obj = sample().to_coff(&arch);
    let size = rd32(&obj, 20 + 16) as usize;
    let keys: Vec<(u16, u16)> = walk(&obj[60..60 + size])
        .iter()
        .map(|l| (l.ty, l.id))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "the loader binary-searches these tables");
    assert_eq!(keys[0], (rsrc::RT_ICON, 1));
    assert_eq!(*keys.last().unwrap(), (rsrc::RT_MANIFEST, 1));
    let mut unique = keys.clone();
    unique.dedup();
    assert_eq!(unique, keys, "no (type, id) collides");
}

/// Both groups: the group ids, their `RT_ICON` members, and that nothing overlaps.
#[test]
fn two_icon_groups_have_disjoint_members_and_the_right_images() {
    let obj = sample().to_coff(&rsrc::arch_for("x86_64").unwrap());
    let size = rd32(&obj, 20 + 16) as usize;
    let sec = &obj[60..60 + size];
    let leaves = walk(sec);
    let blob = |ty, id| {
        let l = leaves
            .iter()
            .find(|l| l.ty == ty && l.id == id)
            .unwrap_or_else(|| panic!("resource ({ty}, {id}) missing"));
        &sec[l.data..l.data + l.size]
    };
    let groups: Vec<u16> = leaves
        .iter()
        .filter(|l| l.ty == rsrc::RT_GROUP_ICON)
        .map(|l| l.id)
        .collect();
    assert_eq!(
        groups,
        [1, 2],
        "group 1 = rusted (default), group 2 = forged"
    );
    let mut seen = Vec::new();
    for (group_id, ico, ids) in [(1, ICO, 1..=6u16), (2, ICO_FORGED, 7..=12u16)] {
        let group = blob(rsrc::RT_GROUP_ICON, group_id);
        assert_eq!((rd16(group, 0), rd16(group, 2)), (0, 1));
        let count = rd16(group, 4) as usize;
        assert_eq!(count, 6);
        assert_eq!(rd16(ico, 4) as usize, count);
        for i in 0..count {
            let id = rd16(group, 6 + 14 * i + 12);
            assert!(
                ids.contains(&id),
                "group {group_id}: RT_ICON {id} out of range"
            );
            assert!(!seen.contains(&id), "RT_ICON {id} used by two groups");
            seen.push(id);
            // The member is the image of the matching .ico entry, byte for byte.
            let e = 6 + 16 * i;
            let (len, off) = (rd32(ico, e + 8) as usize, rd32(ico, e + 12) as usize);
            assert_eq!(blob(rsrc::RT_ICON, id), &ico[off..off + len]);
        }
    }
    assert_ne!(ICO, ICO_FORGED, "the two icons are different");
    assert_eq!(seen.len(), 12);
    let icons = leaves.iter().filter(|l| l.ty == rsrc::RT_ICON).count();
    assert_eq!(icons, 12, "no stray RT_ICON");
}

#[test]
fn icon_group_lists_every_size_and_images_match() {
    let mut r = rsrc::Resources::default();
    r.add_icon(1, 1, ICO).unwrap();
    let obj = r.to_coff(&rsrc::arch_for("x86_64").unwrap());
    let size = rd32(&obj, 20 + 16) as usize;
    let sec = &obj[60..60 + size];
    let leaves = walk(sec);
    let blob = |ty, id| {
        let l = leaves.iter().find(|l| l.ty == ty && l.id == id).unwrap();
        &sec[l.data..l.data + l.size]
    };
    let group = blob(rsrc::RT_GROUP_ICON, 1);
    assert_eq!((rd16(group, 0), rd16(group, 2)), (0, 1));
    let count = rd16(group, 4) as usize;
    assert_eq!(group.len(), 6 + 14 * count);
    let mut sizes = Vec::new();
    for i in 0..count {
        let e = 6 + 14 * i;
        let dim = if group[e] == 0 { 256 } else { group[e] as u32 };
        sizes.push(dim);
        assert_eq!(rd16(group, e + 4), 1, "planes");
        assert_eq!(rd16(group, e + 6), 32, "bit count");
        let image = blob(rsrc::RT_ICON, rd16(group, e + 12));
        assert_eq!(image.len() as u32, rd32(group, e + 8));
        if dim < 256 {
            // BITMAPINFOHEADER of a DIB: width, then height doubled (XOR + AND masks).
            assert_eq!(rd32(image, 4), dim);
            assert_eq!(rd32(image, 8), dim * 2);
        } else {
            assert_eq!(&image[1..4], b"PNG");
        }
    }
    assert_eq!(sizes, [16, 20, 24, 32, 48, 256]);
}

#[test]
fn version_info_nodes_nest_and_carry_the_fixed_info() {
    let v = rsrc::version_info([1, 2, 3, 4], &[("ProductName", "Rusty")]);
    assert_eq!(
        rd16(&v, 0) as usize,
        v.len(),
        "root wLength covers everything"
    );
    assert_eq!((rd16(&v, 2), rd16(&v, 4)), (52, 0));
    let key: Vec<u16> = (0..16).map(|i| rd16(&v, 6 + 2 * i)).collect();
    assert_eq!(String::from_utf16(&key).unwrap(), "VS_VERSION_INFO\0");
    assert_eq!(rd32(&v, 40), 0xFEEF_04BD);
    assert_eq!(rd32(&v, 48), 1 << 16 | 2, "dwFileVersionMS");
    assert_eq!(rd32(&v, 52), 3 << 16 | 4, "dwFileVersionLS");
    // First child (StringFileInfo) starts right after the 52-byte fixed block, 4-aligned.
    let child = 40 + 52;
    assert_eq!(child % 4, 0);
    assert_eq!(rd16(&v, child + 4), 1, "text node");
    assert!(child + rd16(&v, child) as usize <= v.len());
}

#[test]
fn manifest_declares_dpi_codepage_and_privileges() {
    for needle in [
        "PerMonitorV2",
        ">true/pm<",
        "<activeCodePage",
        ">UTF-8<",
        "level=\"asInvoker\"",
        "{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}",
        "@VERSION@",
    ] {
        assert!(MANIFEST.contains(needle), "manifest lacks {needle}");
    }
    assert!(!MANIFEST.contains("Microsoft.Windows.Common-Controls"));
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};

    const EXE: &str = env!("CARGO_BIN_EXE_rterm");
    const RT_ICON: usize = 3;
    const RT_GROUP_ICON: usize = 14;
    const RT_MANIFEST: usize = 24;
    const RT_VERSION: usize = 16;
    const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x2;
    const IMAGE_ICON: u32 = 1;

    #[repr(C)]
    struct IconInfo {
        is_icon: i32,
        x_hotspot: u32,
        y_hotspot: u32,
        mask: *mut c_void,
        color: *mut c_void,
    }

    #[repr(C)]
    struct Bitmap {
        bm_type: i32,
        width: i32,
        height: i32,
        width_bytes: i32,
        planes: u16,
        bits_pixel: u16,
        bits: *mut c_void,
    }

    #[repr(C)]
    struct FixedFileInfo {
        signature: u32,
        struc_version: u32,
        file_version_ms: u32,
        file_version_ls: u32,
        product_version_ms: u32,
        product_version_ls: u32,
        rest: [u32; 6],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn FindResourceW(module: *mut c_void, name: usize, ty: usize) -> *mut c_void;
        fn LoadResource(module: *mut c_void, res: *mut c_void) -> *mut c_void;
        fn LockResource(data: *mut c_void) -> *const u8;
        fn SizeofResource(module: *mut c_void, res: *mut c_void) -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn LoadImageW(
            inst: *mut c_void,
            name: usize,
            kind: u32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> *mut c_void;
        fn DestroyIcon(icon: *mut c_void) -> i32;
        fn GetIconInfo(icon: *mut c_void, info: *mut IconInfo) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn GetObjectW(obj: *mut c_void, size: i32, out: *mut c_void) -> i32;
        fn DeleteObject(obj: *mut c_void) -> i32;
        fn GetBitmapBits(bmp: *mut c_void, count: i32, out: *mut c_void) -> i32;
    }

    #[link(name = "version")]
    extern "system" {
        fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(name: *const u16, handle: u32, len: u32, data: *mut u8) -> i32;
        fn VerQueryValueW(
            block: *const u8,
            sub: *const u16,
            out: *mut *const c_void,
            len: *mut u32,
        ) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn exe_path() -> PathBuf {
        PathBuf::from(EXE)
    }

    /// The built executable mapped as a data file, unloaded on drop.
    struct Module(*mut c_void);

    impl Module {
        fn open() -> Module {
            let path = wide(exe_path().to_str().expect("utf-8 path"));
            // SAFETY: `path` is NUL-terminated UTF-16; a null file handle is required.
            let m = unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_AS_DATAFILE) };
            assert!(!m.is_null(), "LoadLibraryExW failed for {EXE}");
            Module(m)
        }

        /// Bytes of resource `(ty, id)`, or `None` if it does not exist.
        fn resource(&self, ty: usize, id: usize) -> Option<Vec<u8>> {
            // SAFETY: `self.0` is a live module; type/id are MAKEINTRESOURCE integers.
            let res = unsafe { FindResourceW(self.0, id, ty) };
            if res.is_null() {
                return None;
            }
            // SAFETY: `res` was just returned by FindResourceW for this module.
            let (size, ptr) = unsafe {
                let h = LoadResource(self.0, res);
                (SizeofResource(self.0, res) as usize, LockResource(h))
            };
            assert!(!ptr.is_null());
            // SAFETY: LockResource returned a pointer to `size` readable bytes mapped from the
            // module, which stays loaded while `self` lives; the bytes are copied out.
            Some(unsafe { std::slice::from_raw_parts(ptr, size) }.to_vec())
        }
    }

    impl Drop for Module {
        fn drop(&mut self) {
            // SAFETY: `self.0` came from LoadLibraryExW and is released once.
            unsafe { FreeLibrary(self.0) };
        }
    }

    #[test]
    fn manifest_resource_is_embedded_with_the_expected_settings() {
        let m = Module::open();
        let bytes = m.resource(RT_MANIFEST, 1).expect("RT_MANIFEST id 1");
        let text = String::from_utf8(bytes).expect("manifest is UTF-8");
        for needle in ["PerMonitorV2", "true/pm", "activeCodePage", "asInvoker"] {
            assert!(text.contains(needle), "embedded manifest lacks {needle}");
        }
        let version = format!("{}.0", env!("CARGO_PKG_VERSION"));
        assert!(
            text.contains(&format!("version=\"{version}\"")),
            "version not substituted"
        );
        assert!(!text.contains("@VERSION@"));
    }

    #[test]
    fn group_icon_one_exists_and_every_icon_image_is_present() {
        let m = Module::open();
        let group = m.resource(RT_GROUP_ICON, 1).expect("RT_GROUP_ICON id 1");
        let count = u16::from_le_bytes([group[4], group[5]]) as usize;
        assert_eq!(count, 6);
        for i in 0..count {
            let id = u16::from_le_bytes([group[6 + 14 * i + 12], group[6 + 14 * i + 13]]);
            assert!(
                m.resource(RT_ICON, id as usize).is_some(),
                "RT_ICON {id} missing"
            );
        }
    }

    #[test]
    fn group_icon_two_exists_and_every_icon_image_is_present() {
        let m = Module::open();
        let group = m.resource(RT_GROUP_ICON, 2).expect("RT_GROUP_ICON id 2");
        let count = u16::from_le_bytes([group[4], group[5]]) as usize;
        assert_eq!(count, 6);
        for i in 0..count {
            let id = u16::from_le_bytes([group[6 + 14 * i + 12], group[6 + 14 * i + 13]]);
            assert!(
                (7..=12).contains(&id),
                "group 2 member {id} overlaps group 1"
            );
            assert!(
                m.resource(RT_ICON, id as usize).is_some(),
                "RT_ICON {id} missing"
            );
        }
        assert!(m.resource(RT_GROUP_ICON, 3).is_none());
    }

    #[test]
    fn group_one_is_the_rusted_icon_and_group_two_the_forged_one() {
        let m = Module::open();
        for (group_id, ico) in [(1, super::ICO), (2, super::ICO_FORGED)] {
            let group = m.resource(RT_GROUP_ICON, group_id).unwrap();
            for i in 0..6 {
                let id = u16::from_le_bytes([group[6 + 14 * i + 12], group[6 + 14 * i + 13]]);
                let e = 6 + 16 * i;
                let rd =
                    |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
                let (len, off) = (rd(e + 8), rd(e + 12));
                assert_eq!(
                    m.resource(RT_ICON, id as usize).unwrap(),
                    &ico[off..off + len],
                    "group {group_id} image {i} differs from its .ico"
                );
            }
        }
    }

    /// Colour bitmap bits (BGRA) of the icon loaded from `group` at `size` px.
    fn icon_pixels(m: &Module, group: usize, size: i32) -> Vec<u8> {
        // SAFETY: `m.0` is a live module and `group` a MAKEINTRESOURCE group icon id.
        let icon = unsafe { LoadImageW(m.0, group, IMAGE_ICON, size, size, 0) };
        assert!(
            !icon.is_null(),
            "LoadImageW group {group} failed at {size} px"
        );
        let mut info = IconInfo {
            is_icon: 0,
            x_hotspot: 0,
            y_hotspot: 0,
            mask: null_mut(),
            color: null_mut(),
        };
        // SAFETY: `icon` is live and `info` writable.
        assert_ne!(unsafe { GetIconInfo(icon, &mut info) }, 0);
        let mut buf = vec![0u8; (size * size * 4) as usize];
        // SAFETY: `info.color` is a bitmap created by GetIconInfo; `buf` has room for the
        // whole 32-bit bitmap. All handles are released once.
        let got = unsafe {
            let got = GetBitmapBits(info.color, buf.len() as i32, buf.as_mut_ptr().cast());
            DeleteObject(info.color);
            DeleteObject(info.mask);
            DestroyIcon(icon);
            got
        };
        assert_eq!(got as usize, buf.len(), "bitmap bits at {size} px");
        buf
    }

    #[test]
    fn both_groups_load_at_every_size_and_differ_from_each_other() {
        let m = Module::open();
        for size in [16, 32, 48, 256] {
            let rusted = icon_pixels(&m, 1, size);
            let forged = icon_pixels(&m, 2, size);
            assert_ne!(rusted, forged, "groups 1 and 2 look the same at {size} px");
        }
    }

    #[test]
    fn icon_loads_at_every_size_from_the_resource() {
        let m = Module::open();
        for (group, size) in [1usize, 2]
            .into_iter()
            .flat_map(|g| [16, 20, 24, 32, 48, 256].map(move |s| (g, s)))
        {
            // SAFETY: `m.0` is a live module and `group` is MAKEINTRESOURCE(1 or 2).
            let icon = unsafe { LoadImageW(m.0, group, IMAGE_ICON, size, size, 0) };
            assert!(
                !icon.is_null(),
                "LoadImageW group {group} failed at {size} px"
            );
            let mut info = IconInfo {
                is_icon: 0,
                x_hotspot: 0,
                y_hotspot: 0,
                mask: null_mut(),
                color: null_mut(),
            };
            // SAFETY: `icon` is a live icon handle and `info` a writable ICONINFO.
            assert_ne!(unsafe { GetIconInfo(icon, &mut info) }, 0);
            let mut bmp = Bitmap {
                bm_type: 0,
                width: 0,
                height: 0,
                width_bytes: 0,
                planes: 0,
                bits_pixel: 0,
                bits: null_mut(),
            };
            let len = std::mem::size_of::<Bitmap>() as i32;
            // SAFETY: `info.color` is the colour bitmap GetIconInfo created; `bmp` is a
            // writable BITMAP of `len` bytes. Both bitmaps and the icon are released once.
            unsafe {
                assert_eq!(
                    GetObjectW(info.color, len, (&mut bmp as *mut Bitmap).cast()),
                    len
                );
                DeleteObject(info.color);
                DeleteObject(info.mask);
                DestroyIcon(icon);
            }
            assert_eq!((bmp.width, bmp.height), (size, size), "icon size");
        }
    }

    #[test]
    fn version_info_reports_product_name_and_version() {
        let path = wide(exe_path().to_str().expect("utf-8 path"));
        let mut handle = 0u32;
        // SAFETY: `path` is NUL-terminated UTF-16 and `handle` is writable.
        let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), &mut handle) };
        assert!(size > 0, "no version resource");
        let mut block = vec![0u8; size as usize];
        // SAFETY: `block` has `size` writable bytes.
        assert_ne!(
            unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, block.as_mut_ptr()) },
            0
        );
        let query = |sub: &str| -> Option<(*const c_void, u32)> {
            let sub = wide(sub);
            let (mut ptr, mut len) = (null(), 0u32);
            // SAFETY: `block` holds the version block, `sub` is NUL-terminated UTF-16 and the
            // out parameters are writable; the returned pointer points into `block`.
            let ok = unsafe { VerQueryValueW(block.as_ptr(), sub.as_ptr(), &mut ptr, &mut len) };
            (ok != 0).then_some((ptr, len))
        };
        let text = |sub: &str| -> String {
            let (ptr, len) = query(sub).unwrap_or_else(|| panic!("missing {sub}"));
            // SAFETY: for string values `len` counts UTF-16 units (with the NUL) at `ptr`.
            let units = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), len as usize) };
            String::from_utf16_lossy(units)
                .trim_end_matches('\0')
                .to_string()
        };
        let (ptr, len) = query("\\VarFileInfo\\Translation").expect("translation");
        assert_eq!(len, 4);
        // SAFETY: 4 readable bytes at `ptr`; unaligned read.
        assert_eq!(unsafe { ptr.cast::<u32>().read_unaligned() }, 0x04B0_0409);
        let base = "\\StringFileInfo\\040904B0\\";
        assert_eq!(text(&format!("{base}ProductName")), "Rusty");
        assert_eq!(text(&format!("{base}FileDescription")), "Rusty terminal");
        assert_eq!(
            text(&format!("{base}FileVersion")),
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(text(&format!("{base}OriginalFilename")), "rterm.exe");
        let (ptr, len) = query("\\").expect("fixed file info");
        assert!(len as usize >= std::mem::size_of::<FixedFileInfo>());
        // SAFETY: `len` covers a whole VS_FIXEDFILEINFO at `ptr`; unaligned read.
        let fixed = unsafe { ptr.cast::<FixedFileInfo>().read_unaligned() };
        assert_eq!(fixed.signature, 0xFEEF_04BD);
        let minor: u32 = env!("CARGO_PKG_VERSION_MINOR").parse().unwrap();
        assert_eq!(fixed.file_version_ms & 0xFFFF, minor);
        assert_eq!(fixed.file_version_ms, fixed.product_version_ms);
        assert_eq!(fixed.file_version_ls, fixed.product_version_ls);
    }

    #[test]
    fn missing_resource_is_reported_as_missing() {
        let m = Module::open();
        assert!(m.resource(RT_VERSION, 99).is_none());
    }
}
