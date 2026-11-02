//! Tests of the decoders and of the store driven directly (the grid-level behavior, such as
//! scrolling, is in `tests/graphics.rs`).

mod vectors;

use super::*;
use vectors::*;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

/// Same generator as `scripts/graphics-vectors.py`.
fn lcg(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7FFF_FFFF;
            (x >> 16) as u8
        })
        .collect()
}

fn pattern_text(n: usize) -> Vec<u8> {
    let words: [&[u8]; 7] = [
        b"rust", b"iron", b"ember", b"forge", b"patina", b"bevel", b"rivet",
    ];
    let r = lcg(n, 12345);
    let mut out = Vec::new();
    let mut i = 0;
    while out.len() < n {
        out.extend_from_slice(words[r[i % r.len()] as usize % words.len()]);
        out.push(b' ');
        i += 1;
    }
    out.truncate(n);
    out
}

// ----- inflate -----

#[test]
fn inflate_decodes_dynamic_fixed_and_stored_blocks() {
    let text = pattern_text(3000);
    for (name, hex) in [
        ("dynamic", TEXT_DYNAMIC),
        ("fixed", TEXT_FIXED),
        ("stored", TEXT_STORED),
    ] {
        let out = inflate::zlib_decompress(&unhex(hex), 1 << 20)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(out, text, "{name}");
    }
    assert_eq!(
        inflate::zlib_decompress(&unhex(NOISE_ZLIB), 1 << 20).unwrap(),
        lcg(900, 12345)
    );
    assert_eq!(
        inflate::zlib_decompress(&unhex(EMPTY_ZLIB), 10).unwrap(),
        b""
    );
    let run = inflate::zlib_decompress(&unhex(RUN_ZLIB), 1 << 20).unwrap();
    assert_eq!(run, vec![b'a'; 70000]);
}

#[test]
fn inflate_enforces_the_output_limit() {
    let z = unhex(TEXT_DYNAMIC);
    assert_eq!(
        inflate::zlib_decompress(&z, 2999),
        Err(inflate::Error::TooLarge)
    );
    assert!(inflate::zlib_decompress(&z, 3000).is_ok());
    assert_eq!(
        inflate::zlib_decompress(&unhex(RUN_ZLIB), 69_999),
        Err(inflate::Error::TooLarge)
    );
    assert_eq!(
        inflate::zlib_decompress(&unhex(TEXT_STORED), 100),
        Err(inflate::Error::TooLarge)
    );
}

#[test]
fn inflate_checks_the_header_and_the_checksum() {
    let mut z = unhex(TEXT_FIXED);
    let last = z.len() - 1;
    z[last] ^= 1;
    assert_eq!(
        inflate::zlib_decompress(&z, 1 << 20),
        Err(inflate::Error::Checksum)
    );
    let mut z = unhex(TEXT_FIXED);
    z[0] = 0x79;
    assert_eq!(
        inflate::zlib_decompress(&z, 1 << 20),
        Err(inflate::Error::Header)
    );
    let mut z = unhex(TEXT_FIXED);
    z[1] |= 0x20; // preset dictionary flag
    assert!(inflate::zlib_decompress(&z, 1 << 20).is_err());
    assert_eq!(
        inflate::zlib_decompress(&[], 10),
        Err(inflate::Error::Truncated)
    );
}

#[test]
fn inflate_rejects_every_truncation_and_survives_bit_flips() {
    for hex in [TEXT_DYNAMIC, TEXT_FIXED, TEXT_STORED, NOISE_ZLIB] {
        let z = unhex(hex);
        for cut in 0..z.len() {
            assert!(
                inflate::zlib_decompress(&z[..cut], 1 << 20).is_err(),
                "cut {cut}"
            );
        }
        let noise = lcg(z.len() * 8, 99);
        for (i, r) in noise.iter().enumerate() {
            let mut m = z.clone();
            m[i % z.len()] ^= 1 << (r % 8);
            // Whatever happens, no panic and no output past the limit.
            if let Ok(out) = inflate::zlib_decompress(&m, 5000) {
                assert!(out.len() <= 5000);
            }
        }
    }
}

#[test]
fn inflate_survives_random_streams() {
    let mut x = 0x2545_F491u32;
    for round in 0..3000 {
        let n = 1 + round % 200;
        let data: Vec<u8> = (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        if let Ok(out) = inflate::inflate(&data, 10_000) {
            assert!(out.len() <= 10_000);
        }
        let mut z = vec![0x78, 0x9C];
        z.extend_from_slice(&data);
        let _ = inflate::zlib_decompress(&z, 10_000);
    }
}

#[test]
fn adler32_matches_the_known_value() {
    assert_eq!(inflate::adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(inflate::adler32(b""), 1);
    // Long enough to need the modulo more than once.
    assert_eq!(inflate::adler32(&vec![0xFF; 100_000]), {
        let (mut a, mut b) = (1u64, 0u64);
        for _ in 0..100_000 {
            a = (a + 255) % 65521;
            b = (b + a) % 65521;
        }
        ((b << 16) | a) as u32
    });
}

// ----- png -----

#[test]
fn png_vectors_decode_exactly() {
    type Vector = (&'static str, u32, u32, &'static str);
    let all: [(&str, Vector); 21] = [
        ("gray8", PNG_GRAY8),
        ("gray1", PNG_GRAY1),
        ("gray2", PNG_GRAY2),
        ("gray4", PNG_GRAY4),
        ("gray16", PNG_GRAY16),
        ("rgb8", PNG_RGB8),
        ("rgb16", PNG_RGB16),
        ("rgba8", PNG_RGBA8),
        ("rgba16", PNG_RGBA16),
        ("graya8", PNG_GRAYA8),
        ("graya16", PNG_GRAYA16),
        ("pal8 trns", PNG_PAL8_TRNS),
        ("pal4", PNG_PAL4),
        ("pal1", PNG_PAL1),
        ("pal2", PNG_PAL2),
        ("gray key", PNG_GRAY8_KEY),
        ("rgb key", PNG_RGB8_KEY),
        ("rgb adam7", PNG_RGB8_ADAM7),
        ("rgba adam7", PNG_RGBA8_ADAM7),
        ("gray4 adam7", PNG_GRAY4_ADAM7),
        ("one pixel", PNG_ONE_PIXEL),
    ];
    for (name, (png_hex, w, h, rgba_hex)) in all {
        let img = png::decode(&unhex(png_hex), 1 << 20).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!((img.width, img.height), (w, h), "{name}");
        assert_eq!(img.rgba, unhex(rgba_hex), "{name}");
    }
}

#[test]
fn png_refuses_absurd_sizes_before_allocating() {
    let mut p = unhex(PNG_ONE_PIXEL.0);
    // Patch the IHDR width/height (bytes 16..24); the CRC is not checked.
    p[16..20].copy_from_slice(&0x7FFF_FFFFu32.to_be_bytes());
    assert_eq!(png::decode(&p, 1 << 24).err(), Some(png::Error::Size));
    p[16..20].copy_from_slice(&16_000u32.to_be_bytes());
    p[20..24].copy_from_slice(&16_000u32.to_be_bytes());
    assert_eq!(png::decode(&p, 1 << 24).err(), Some(png::Error::Size));
    p[16..24].copy_from_slice(&[0; 8]);
    assert_eq!(png::decode(&p, 1 << 24).err(), Some(png::Error::Size));
}

#[test]
fn png_rejects_bad_headers_and_survives_corruption() {
    let good = unhex(PNG_RGB8_ADAM7.0);
    assert!(png::decode(&[], 1 << 20).is_err());
    assert!(png::decode(&good[..8], 1 << 20).is_err());
    // Without its IEND chunk (12 bytes) and the CRC of the last IDAT (4) all the pixels are still there.
    for cut in 0..good.len() - 16 {
        assert!(png::decode(&good[..cut], 1 << 20).is_err(), "cut {cut}");
    }
    // Invalid depth / color combinations.
    for (depth, color) in [(16u8, 3u8), (3, 0), (1, 2), (8, 5), (4, 6)] {
        let mut p = good.clone();
        p[24] = depth;
        p[25] = color;
        assert!(png::decode(&p, 1 << 20).is_err(), "{depth} {color}");
    }
    let noise = lcg(4000, 5);
    for (i, r) in noise.iter().enumerate() {
        let mut p = good.clone();
        p[i % good.len()] ^= r | 1;
        let _ = png::decode(&p, 1 << 20);
    }
    let mut x = 7u32;
    for _ in 0..500 {
        let mut p = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        for _ in 0..40 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            p.push((x >> 24) as u8);
        }
        let _ = png::decode(&p, 1 << 20);
    }
}

#[test]
fn png_pixels_over_the_limit_are_refused() {
    let p = unhex(PNG_RGB8_ADAM7.0); // 13 x 11 = 143 pixels
    assert!(png::decode(&p, 143).is_ok());
    assert_eq!(png::decode(&p, 142).err(), Some(png::Error::Size));
}

// ----- the store, driven through kitty commands -----

fn anchor() -> Anchor {
    Anchor {
        alt: false,
        top: 100,
        rows: 24,
        cols: 80,
        row: 3,
        col: 5,
    }
}

fn run(g: &mut Graphics, a: &Anchor, apc: &str) -> Output {
    g.apc_start();
    for b in apc.bytes() {
        g.apc_put(b);
    }
    g.apc_end(a)
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        s.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    s
}

fn rgb_cmd(control: &str, w: usize, h: usize) -> String {
    let data: Vec<u8> = (0..w * h * 3).map(|i| (i * 7) as u8).collect();
    format!("G{control},f=24,s={w},v={h};{}", b64(&data))
}

fn reply(out: &Output) -> String {
    String::from_utf8_lossy(&out.reply).into_owned()
}

#[test]
fn transmit_and_display_places_the_image_at_the_cursor() {
    let mut g = Graphics::new();
    let a = anchor();
    let out = run(&mut g, &a, &rgb_cmd("a=T,i=7", 20, 40));
    assert_eq!(reply(&out), "\x1b_Gi=7;OK\x1b\\");
    let p = &g.placements()[0];
    assert_eq!((p.image, p.line, p.col, p.alt), (7, 103, 5, false));
    // 20 x 40 pixels in 8 x 16 cells: 3 columns, 3 rows.
    assert_eq!((p.cols, p.rows), (3, 3));
    assert_eq!((p.width, p.height), (20, 40));
    assert_eq!(
        out.advance,
        Some(Advance {
            down: 2,
            right: Some(3)
        })
    );
    let img = g.image(7).unwrap();
    assert_eq!(
        (img.width, img.height, img.rgba.len()),
        (20, 40, 20 * 40 * 4)
    );
    assert_eq!(&img.rgba[..8], &[0, 7, 14, 255, 21, 28, 35, 255]);
    assert_eq!(g.memory_used(), 20 * 40 * 4);
}

#[test]
fn no_cursor_movement_with_c1_and_quiet_modes() {
    let mut g = Graphics::new();
    let a = anchor();
    let out = run(&mut g, &a, &rgb_cmd("a=T,i=1,C=1", 4, 4));
    assert_eq!(out.advance, None);
    assert!(reply(&out).contains("OK"));
    let out = run(&mut g, &a, &rgb_cmd("a=T,i=2,q=1", 4, 4));
    assert!(out.reply.is_empty(), "q=1 hides OK");
    assert!(out.advance.is_some());
    // An error with q=1 is still reported; with q=2 it is not.
    let out = run(&mut g, &a, "Ga=p,i=99,q=1");
    assert_eq!(reply(&out), "\x1b_Gi=99;ENOENT:Image not found\x1b\\");
    assert!(run(&mut g, &a, "Ga=p,i=99,q=2").reply.is_empty());
    // No id: never a reply.
    assert!(run(&mut g, &a, "Ga=p,i=0").reply.is_empty());
    assert!(run(&mut g, &a, &rgb_cmd("a=T", 4, 4)).reply.is_empty());
}

#[test]
fn anonymous_images_go_with_their_last_placement() {
    let mut g = Graphics::new();
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=T", 4, 4));
    assert_eq!(g.image_count(), 1);
    assert!(g.placements()[0].image >= AUTO_ID_BASE);
    g.drop_alt();
    g.truncate_from(false, 0);
    assert_eq!(g.image_count(), 0);
    assert_eq!(g.memory_used(), 0);
    // A named image stays.
    run(&mut g, &a, &rgb_cmd("a=T,i=3", 4, 4));
    g.truncate_from(false, 0);
    assert_eq!(g.image_count(), 1);
}

#[test]
fn image_numbers_get_an_assigned_id() {
    let mut g = Graphics::new();
    let a = anchor();
    let out = run(&mut g, &a, &rgb_cmd("a=t,I=13", 2, 2));
    let r = reply(&out);
    assert!(r.starts_with("\x1b_Gi=") && r.contains(",I=13;OK"), "{r}");
    assert_eq!(g.image_count(), 1);
    // Placing by number finds it.
    let out = run(&mut g, &a, "Ga=p,I=13");
    assert!(reply(&out).contains("I=13;OK"));
    assert_eq!(g.placements().len(), 1);
    // Both i and I is an error.
    let out = run(&mut g, &a, &rgb_cmd("a=t,i=5,I=6", 2, 2));
    assert!(reply(&out).contains("EINVAL"));
}

#[test]
fn query_reports_support_without_storing() {
    let mut g = Graphics::new();
    let a = anchor();
    let out = run(&mut g, &a, "Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA");
    assert_eq!(reply(&out), "\x1b_Gi=31;OK\x1b\\");
    assert_eq!(g.image_count(), 0);
    let out = run(&mut g, &a, "Gi=31,s=1,v=1,a=q,t=f,f=24;AAAA");
    assert!(reply(&out).contains("ENOTSUP"), "{}", reply(&out));
    let out = run(&mut g, &a, "Gi=31,s=2,v=2,a=q,f=24;AAAA");
    assert!(reply(&out).contains("ENODATA"));
}

#[test]
fn medium_other_than_direct_is_an_error() {
    let mut g = Graphics::new();
    let a = anchor();
    for t in ["f", "t", "s"] {
        let out = run(&mut g, &a, &format!("Ga=T,i=1,t={t},f=100;L3RtcC94"));
        assert!(reply(&out).contains("ENOTSUP"), "{t}");
    }
    assert_eq!(g.image_count(), 0);
}

#[test]
fn chunked_transfers_join_their_payload() {
    let mut g = Graphics::new();
    let a = anchor();
    let data: Vec<u8> = (0..4 * 4 * 4).map(|i| i as u8).collect();
    let text = b64(&data);
    let (p1, rest) = text.split_at(24);
    let (p2, p3) = rest.split_at(20);
    assert!(run(&mut g, &a, &format!("Ga=T,i=9,f=32,s=4,v=4,m=1;{p1}"))
        .reply
        .is_empty());
    assert!(g.is_receiving());
    assert!(run(&mut g, &a, &format!("Gm=1;{p2}")).reply.is_empty());
    assert_eq!(g.image_count(), 0);
    let out = run(&mut g, &a, &format!("Gm=0;{p3}"));
    assert_eq!(reply(&out), "\x1b_Gi=9;OK\x1b\\");
    assert!(!g.is_receiving());
    assert_eq!(g.image(9).unwrap().rgba, data);
    assert_eq!(g.placements().len(), 1);
}

#[test]
fn zlib_compressed_raw_data_is_inflated() {
    let mut g = Graphics::new();
    let a = anchor();
    // The 70000-byte run vector (all 'a' = 0x61) is 100 x 175 pixels of RGBA.
    let z = unhex(RUN_ZLIB);
    let text = b64(&z);
    let out = run(&mut g, &a, &format!("Ga=t,i=1,f=32,o=z,s=100,v=175;{text}"));
    assert!(reply(&out).contains("OK"), "{}", reply(&out));
    let img = g.image(1).unwrap();
    assert_eq!((img.width, img.height), (100, 175));
    assert!(img.rgba.iter().all(|&b| b == 0x61));
    // Output bigger than the declared size is refused.
    let out = run(&mut g, &a, &format!("Ga=t,i=2,f=32,o=z,s=10,v=10;{text}"));
    assert!(reply(&out).contains("EINVAL"), "{}", reply(&out));
}

#[test]
fn png_payloads_are_decoded() {
    let mut g = Graphics::new();
    let a = anchor();
    let png = unhex(PNG_RGBA8.0);
    let out = run(&mut g, &a, &format!("Ga=T,i=4,f=100;{}", b64(&png)));
    assert!(reply(&out).contains("OK"));
    assert_eq!(g.image(4).unwrap().rgba, unhex(PNG_RGBA8.3));
    let out = run(&mut g, &a, &format!("Ga=T,i=5,f=100;{}", b64(&png[..40])));
    assert!(reply(&out).contains("EBADPNG"), "{}", reply(&out));
}

#[test]
fn bad_payloads_and_formats_are_errors() {
    let mut g = Graphics::new();
    let a = anchor();
    assert!(reply(&run(&mut g, &a, "Ga=t,i=1,f=24,s=1,v=1;!!!!")).contains("base64"));
    assert!(reply(&run(&mut g, &a, "Ga=t,i=1,f=99,s=1,v=1;AAAA")).contains("EINVAL"));
    assert!(reply(&run(&mut g, &a, "Ga=t,i=1,f=24;AAAA")).contains("EINVAL"));
    assert!(reply(&run(&mut g, &a, "Ga=t,i=1,f=24,s=99999,v=99999;AAAA")).contains("EINVAL"));
    assert!(reply(&run(&mut g, &a, "Ga=t,i=1,f=24,s=9000,v=9000;AAAA")).contains("EFBIG"));
    assert!(reply(&run(&mut g, &a, "Ga=t,i=1,f=24,s=1,v=1,o=x;AAAA")).contains("EINVAL"));
    assert!(reply(&run(&mut g, &a, "Ga=f,i=1")).contains("ENOTSUP"));
    assert!(reply(&run(&mut g, &a, &rgb_cmd("a=T,i=1,U=1", 2, 2))).contains("ENOTSUP"));
    assert_eq!(g.image_count(), 0);
}

#[test]
fn malformed_commands_never_panic() {
    let mut g = Graphics::new();
    let a = anchor();
    let samples = [
        "G",
        "Ga",
        "Ga=",
        ",,,,",
        "Gz=-99999999999999999999,a=T",
        "Gi=4294967295,a=p",
        "Ga=d,d=",
        "Ga=d,d=p,x=0,y=0",
        "Ga=d,d=P,x=999999999,y=999999999",
        "Ga=p,i=1,c=999999,r=999999",
        "Ga=T,s=1,v=1,f=24,c=4000000000,r=1;AAAA",
        "Gm=1",
        "Gm=0",
        "Xnot kitty",
        "",
        "Ga=T,s=1,v=1,f=24,x=99,y=99,w=99,h=99;AAAA",
        "Ga=T,s=1,v=1,f=24,X=9999,Y=9999;AAAA",
    ];
    for s in samples {
        let _ = run(&mut g, &a, s);
    }
    let noise = lcg(20_000, 3);
    for chunk in noise.chunks(37) {
        g.apc_start();
        g.apc_put(b'G');
        for &b in chunk {
            g.apc_put(b);
        }
        let _ = g.apc_end(&a);
    }
}

#[test]
fn geometry_follows_columns_rows_offsets_and_the_source_rectangle() {
    let mut g = Graphics::new();
    g.set_cell_size(10, 20);
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 100, 50));
    // c and r: scaled to exactly that many cells.
    run(&mut g, &a, "Ga=p,i=1,p=1,c=4,r=2");
    let p = g.placements().last().unwrap().clone();
    assert_eq!((p.cols, p.rows, p.width, p.height), (4, 2, 40, 40));
    // Only c: the height keeps the aspect ratio (100 x 50 -> 40 x 20).
    run(&mut g, &a, "Ga=p,i=1,p=2,c=4");
    let p = g.placements().last().unwrap().clone();
    assert_eq!((p.cols, p.rows, p.width, p.height), (4, 1, 40, 20));
    // Only r: the width keeps it (r=2 -> 40 high -> 80 wide).
    run(&mut g, &a, "Ga=p,i=1,p=3,r=2");
    let p = g.placements().last().unwrap().clone();
    assert_eq!((p.cols, p.rows, p.width, p.height), (8, 2, 80, 40));
    // Offsets inside the first cell can add a column and a row.
    run(&mut g, &a, "Ga=p,i=1,p=4,c=2,r=1,X=5,Y=7");
    let p = g.placements().last().unwrap().clone();
    assert_eq!((p.cols, p.rows, p.x_off, p.y_off), (3, 2, 5, 7));
    // A source rectangle: natural size of the part.
    run(&mut g, &a, "Ga=p,i=1,p=5,x=10,y=10,w=30,h=30");
    let p = g.placements().last().unwrap().clone();
    assert_eq!(p.src, (10, 10, 30, 30));
    assert_eq!((p.cols, p.rows, p.width, p.height), (3, 2, 30, 30));
    // Past the image: clamped.
    run(&mut g, &a, "Ga=p,i=1,p=6,x=90,y=0,w=50,h=999");
    let p = g.placements().last().unwrap().clone();
    assert_eq!(p.src, (90, 0, 10, 50));
}

#[test]
fn rect_scales_with_the_cell_size() {
    let mut g = Graphics::new();
    g.set_cell_size(10, 20);
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 40, 40));
    run(&mut g, &a, "Ga=p,i=1,X=4,Y=6");
    let p = g.placements()[0].clone();
    assert_eq!(p.rect(10, 20), (54, 6, 40, 40));
    // Twice the cell size (a larger font): everything doubles.
    assert_eq!(p.rect(20, 40), (108, 12, 80, 80));
}

#[test]
fn placing_again_with_the_same_ids_replaces_the_placement() {
    let mut g = Graphics::new();
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 8, 8));
    run(&mut g, &a, "Ga=p,i=1,p=7");
    run(&mut g, &a, "Ga=p,i=1,p=7,z=3");
    assert_eq!(g.placements().len(), 1);
    assert_eq!(g.placements()[0].z, 3);
    // Without a placement id they pile up.
    run(&mut g, &a, "Ga=p,i=1");
    run(&mut g, &a, "Ga=p,i=1");
    assert_eq!(g.placements().len(), 3);
    // Retransmitting the image drops its placements.
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 8, 8));
    assert_eq!(g.placements().len(), 0);
}

fn place_at(g: &mut Graphics, id: u32, row: u32, col: u32, extra: &str) {
    let a = Anchor {
        row,
        col,
        ..anchor()
    };
    run(g, &a, &format!("Ga=p,i={id},c=2,r=2{extra}"));
}

fn setup_grid_of_placements() -> Graphics {
    let mut g = Graphics::new();
    let a = anchor();
    for id in 1..=4 {
        run(&mut g, &a, &rgb_cmd(&format!("a=t,i={id}"), 4, 4));
    }
    place_at(&mut g, 1, 0, 0, "");
    place_at(&mut g, 2, 5, 10, ",z=-1");
    place_at(&mut g, 3, 5, 12, ",z=2");
    place_at(&mut g, 4, 10, 20, "");
    g
}

fn images_left(g: &Graphics) -> Vec<u32> {
    let mut v: Vec<u32> = g.placements().iter().map(|p| p.image).collect();
    v.sort_unstable();
    v
}

#[test]
fn delete_targets() {
    let a = anchor(); // cursor at row 3, col 5; top = 100
    let cmd = |g: &mut Graphics, s: &str| {
        let _ = run(g, &a, s);
    };
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=a");
    assert!(g.placements().is_empty());
    assert_eq!(g.image_count(), 4, "d=a keeps the data");
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=A");
    assert_eq!(g.image_count(), 0, "d=A frees it");
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=i,i=2");
    assert_eq!(images_left(&g), vec![1, 3, 4]);
    assert_eq!(g.image_count(), 4);
    cmd(&mut g, "Ga=d,d=I,i=3");
    assert_eq!(images_left(&g), vec![1, 4]);
    assert_eq!(g.image_count(), 3);
    // d=i with a placement id only removes that placement.
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=p,i=1,p=9");
    assert_eq!(g.placements().len(), 5);
    cmd(&mut g, "Ga=d,d=i,i=1,p=9");
    assert_eq!(g.placements().len(), 4);
    // At a cell (1-based x, y relative to the screen).
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=p,x=13,y=7"); // row 6, col 12: covers placements 2 (cols 10-11?) no, 3
    assert_eq!(images_left(&g), vec![1, 2, 4]);
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=q,x=13,y=7,z=2");
    assert_eq!(images_left(&g), vec![1, 2, 4]);
    cmd(&mut g, "Ga=d,d=q,x=13,y=7,z=0");
    assert_eq!(images_left(&g), vec![1, 2, 4], "wrong z deletes nothing");
    // By column, row and z-index.
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=x,x=21");
    assert_eq!(images_left(&g), vec![1, 2, 3]);
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=y,y=6");
    assert_eq!(images_left(&g), vec![1, 4]);
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=z,z=-1");
    assert_eq!(images_left(&g), vec![1, 3, 4]);
    // By image id range.
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=d,d=r,x=2,y=3");
    assert_eq!(images_left(&g), vec![1, 4]);
    // By image number (the newest image with it).
    let mut g = setup_grid_of_placements();
    cmd(&mut g, &rgb_cmd("a=t,I=77", 2, 2));
    cmd(&mut g, "Ga=p,I=77");
    assert_eq!(g.placements().len(), 5);
    cmd(&mut g, "Ga=d,d=n,I=77");
    assert_eq!(g.placements().len(), 4);
    // At the cursor: put an image there first (row 3, col 5).
    let mut g = setup_grid_of_placements();
    cmd(&mut g, "Ga=p,i=1,c=3,r=1");
    assert_eq!(g.placements().len(), 5);
    cmd(&mut g, "Ga=d,d=c");
    assert_eq!(g.placements().len(), 4);
    // Unknown targets do nothing.
    cmd(&mut g, "Ga=d,d=?");
    assert_eq!(g.placements().len(), 4);
}

#[test]
fn delete_all_only_touches_the_visible_screen() {
    let mut g = Graphics::new();
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=T,i=1", 4, 4));
    // Same image placed far above the visible screen (in the scrollback).
    let old = Anchor { top: 0, ..a };
    run(&mut g, &old, "Ga=p,i=1");
    run(&mut g, &a, "Ga=d,d=a");
    assert_eq!(g.placements().len(), 1);
    assert_eq!(g.placements()[0].line, 3);
}

#[test]
fn z_order_is_back_to_front() {
    let mut g = setup_grid_of_placements();
    let order: Vec<u32> = g
        .placements_on(false, 0, u64::MAX)
        .iter()
        .map(|p| p.image)
        .collect();
    assert_eq!(order, vec![2, 1, 4, 3]);
    // Only the lines asked for.
    let near: Vec<u32> = g
        .placements_on(false, 105, 105)
        .iter()
        .map(|p| p.image)
        .collect();
    assert_eq!(near, vec![2, 3]);
    assert!(g.placements_on(true, 0, u64::MAX).is_empty());
    let _ = g.take_dirty();
}

#[test]
fn memory_budget_evicts_least_recently_used_images() {
    let mut g = Graphics::new();
    g.set_memory_mb(1);
    let a = anchor();
    // Each is 300 x 300 x 4 = 360 000 bytes; two fit in 1 MiB, three do not.
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 300, 300));
    run(&mut g, &a, &rgb_cmd("a=t,i=2", 300, 300));
    assert_eq!(g.image_count(), 2);
    run(&mut g, &a, &rgb_cmd("a=t,i=3", 300, 300));
    assert_eq!(g.image_count(), 2);
    assert!(g.image(1).is_none(), "the oldest went");
    assert!(g.memory_used() <= g.memory_budget());
    // A placed image outlives unplaced ones.
    run(&mut g, &a, "Ga=p,i=2");
    run(&mut g, &a, &rgb_cmd("a=t,i=4", 300, 300));
    assert!(g.image(2).is_some() && g.image(3).is_none() && g.image(4).is_some());
    // Evicting an image removes its placements.
    run(&mut g, &a, &rgb_cmd("a=t,i=5", 300, 300));
    run(&mut g, &a, "Ga=p,i=5");
    run(&mut g, &a, &rgb_cmd("a=t,i=6", 300, 300));
    assert!(g.image(2).is_none() && g.image(5).is_some());
    assert_eq!(g.placements().len(), 1);
    assert_eq!(g.placements()[0].image, 5);
}

#[test]
fn one_image_over_the_budget_is_refused() {
    let mut g = Graphics::new();
    g.set_memory_mb(1);
    let a = anchor();
    // 600 x 600 x 4 = 1.44 MB > 1 MiB.
    let out = run(&mut g, &a, &rgb_cmd("a=t,i=1", 600, 600));
    assert!(
        reply(&out).contains("EFBIG") || reply(&out).contains("ENOMEM"),
        "{}",
        reply(&out)
    );
    assert_eq!(g.image_count(), 0);
    // Shrinking the budget evicts.
    let mut g = Graphics::new();
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 300, 300));
    g.set_memory_mb(1);
    assert_eq!(g.image_count(), 1);
    g.set_memory_mb(0); // clamped to 1
    assert_eq!(g.memory_budget(), 1 << 20);
}

#[test]
fn a_payload_over_the_budget_is_not_buffered() {
    let mut g = Graphics::new();
    g.set_memory_mb(1);
    let a = anchor();
    g.apc_start();
    for &b in b"Ga=t,i=1,f=24,s=2,v=2;" {
        g.apc_put(b);
    }
    for _ in 0..(2 << 20) {
        g.apc_put(b'A');
    }
    let out = g.apc_end(&a);
    assert!(reply(&out).contains("ENOMEM"), "{}", reply(&out));
}

#[test]
fn disabled_graphics_ignore_everything() {
    let mut g = Graphics::new();
    g.set_enabled(false);
    let a = anchor();
    assert!(run(&mut g, &a, &rgb_cmd("a=T,i=1", 4, 4)).reply.is_empty());
    assert_eq!(g.image_count(), 0);
    g.sixel_start(0);
    g.sixel_put(b'~');
    assert_eq!(g.sixel_end(&a), Output::default());
    // Turning them off forgets what was there.
    let mut g = Graphics::new();
    run(&mut g, &a, &rgb_cmd("a=T,i=1", 4, 4));
    g.set_enabled(false);
    assert_eq!(g.image_count(), 0);
    assert!(!g.has_placements());
}

#[test]
fn alt_screen_placements_are_separate() {
    let mut g = Graphics::new();
    let main = anchor();
    let alt = Anchor {
        alt: true,
        top: 0,
        ..main
    };
    run(&mut g, &main, &rgb_cmd("a=T,i=1", 4, 4));
    run(&mut g, &alt, "Ga=p,i=1");
    assert_eq!(g.placements_on(true, 0, 100).len(), 1);
    assert_eq!(g.placements_on(false, 0, 1000).len(), 1);
    // Deleting "all" on the alternate screen leaves the main one.
    run(&mut g, &alt, "Ga=d,d=a");
    assert_eq!(g.placements().len(), 1);
    run(&mut g, &alt, "Ga=p,i=1");
    g.drop_alt();
    assert_eq!(g.placements().len(), 1);
    assert!(!g.placements()[0].alt);
}

#[test]
fn scrolling_regions_move_or_drop_placements() {
    let mut g = Graphics::new();
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 8, 16));
    for (n, row) in [2u32, 5, 6, 9].into_iter().enumerate() {
        let at = Anchor { row, ..a };
        run(&mut g, &at, &format!("Ga=p,i=1,p={}", n + 1));
    }
    let lines = |g: &Graphics| {
        let mut v: Vec<u64> = g.placements().iter().map(|p| p.line).collect();
        v.sort_unstable();
        v
    };
    assert_eq!(lines(&g), vec![102, 105, 106, 109]);
    // Region lines 104..=110 scrolled up by 2: 105 would go to 103 (outside the region) and
    // is removed; 106 -> 104; 109 -> 107; 102 is outside and stays.
    g.scroll_region(false, 104, 110, 2, true);
    assert_eq!(lines(&g), vec![102, 104, 107]);
    // Down by 1: the ones inside move one line.
    g.scroll_region(false, 104, 110, 1, false);
    assert_eq!(lines(&g), vec![102, 105, 108]);
    // Erasing rows removes what touches them.
    g.erase_rows(false, 100, 5, 6);
    assert_eq!(lines(&g), vec![102, 108]);
    g.prune_before(103);
    assert_eq!(lines(&g), vec![108]);
    g.truncate_from(false, 108);
    assert!(lines(&g).is_empty());
}

#[test]
fn dirty_ranges_cover_what_changed() {
    let mut g = Graphics::new();
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=T,i=1", 8, 48));
    assert_eq!(g.take_dirty(), (Some((103, 105)), None));
    assert_eq!(g.take_dirty(), (None, None));
    run(&mut g, &a, "Ga=d,d=a");
    assert_eq!(g.take_dirty(), (Some((103, 105)), None));
}

// ----- sixel -----

fn sixel(g: &mut Graphics, a: &Anchor, p2: u16, data: &str) -> Output {
    g.sixel_start(p2);
    for b in data.bytes() {
        g.sixel_put(b);
    }
    g.sixel_end(a)
}

#[test]
fn sixel_paints_bands_colors_and_repeats() {
    let mut g = Graphics::new();
    let a = anchor();
    // Two registers, a 4 x 12 image: band 1 red, band 2 green with "!" repeat; "$" and "-".
    let out = sixel(&mut g, &a, 1, "#1;2;100;0;0#2;2;0;100;0#1~~~~-#2!4~");
    let p = g.placements()[0].clone();
    let img = g.image(p.image).unwrap();
    assert_eq!((img.width, img.height), (4, 12));
    assert_eq!(&img.rgba[..4], &[255, 0, 0, 255]);
    let row6 = 6 * 4 * 4;
    assert_eq!(&img.rgba[row6..row6 + 4], &[0, 255, 0, 255]);
    // Cursor ends on the line after the image, column 0: 12 px = 1 row of 16 px.
    assert_eq!((p.cols, p.rows), (1, 1));
    assert_eq!(
        out.advance,
        Some(Advance {
            down: 1,
            right: None
        })
    );
    assert!(out.reply.is_empty());
    assert_eq!(p.line, 103);
}

#[test]
fn sixel_transparent_and_background_modes() {
    let mut g = Graphics::new();
    let a = anchor();
    // Only the top pixel of a 2 x 6 image is set (bits=1) in column 0; column 1 is empty.
    sixel(&mut g, &a, 1, "\"1;1;2;6#3;2;100;100;100#3@$?!1?");
    let img = g.image(g.placements()[0].image).unwrap();
    assert_eq!((img.width, img.height), (2, 6));
    assert_eq!(&img.rgba[..4], &[255, 255, 255, 255]);
    assert_eq!(img.rgba[7], 0, "P2=1 leaves the rest transparent");
    let mut g = Graphics::new();
    sixel(&mut g, &a, 0, "\"1;1;2;6#0;2;0;0;100#3;2;100;100;100#3@");
    let img = g.image(g.placements()[0].image).unwrap();
    assert_eq!(
        &img.rgba[4..8],
        &[0, 0, 255, 255],
        "P2=0 paints the rest with register 0"
    );
}

#[test]
fn sixel_hls_colors() {
    let mut g = Graphics::new();
    let a = anchor();
    // HLS (DEC hue: 120 = red, 240 = green, 0 = blue).
    sixel(
        &mut g,
        &a,
        1,
        "#1;1;120;50;100#2;1;240;50;100#3;1;0;50;100#4;1;0;100;0#5;1;0;0;0#2@#3@#1@#4@#5@",
    );
    let img = g.image(g.placements()[0].image).unwrap();
    let px = |x: usize| &img.rgba[x * 4..x * 4 + 4];
    // "@" paints the top row only.
    assert_eq!(px(0), &[0, 255, 0, 255]);
    assert_eq!(px(1), &[0, 0, 255, 255]);
    assert_eq!(px(2), &[255, 0, 0, 255]);
    assert_eq!(px(3), &[255, 255, 255, 255]);
    assert_eq!(px(4), &[0, 0, 0, 255]);
}

#[test]
fn sixel_limits_and_garbage_are_safe() {
    let mut g = Graphics::new();
    g.set_memory_mb(1);
    let a = anchor();
    // Far too wide: refused, nothing stored.
    let out = sixel(&mut g, &a, 1, "#1;2;100;0;0#1!60000~");
    assert_eq!(out, Output::default());
    assert_eq!(g.image_count(), 0);
    // Too many pixels for the budget.
    let mut data = String::from("#1;2;100;0;0#1");
    for _ in 0..400 {
        data.push_str("!1000~-");
    }
    assert_eq!(sixel(&mut g, &a, 1, &data), Output::default());
    assert_eq!(g.image_count(), 0);
    // Empty and nonsense data.
    assert_eq!(sixel(&mut g, &a, 1, ""), Output::default());
    assert_eq!(
        sixel(&mut g, &a, 1, "#;;;;;;;;99999999999999999999!!!!-$$$"),
        Output::default()
    );
    let noise = lcg(30_000, 8);
    g.sixel_start(0);
    for &b in &noise {
        g.sixel_put(b & 0x7F);
    }
    let _ = g.sixel_end(&a);
}

#[test]
fn xtsmgraphics_reports_registers_and_geometry() {
    let g = Graphics::new();
    assert_eq!(g.report_graphics_attribute(1, 1), b"\x1b[?1;0;256S");
    assert_eq!(g.report_graphics_attribute(2, 1), b"\x1b[?2;0;8192;8192S");
    assert_eq!(g.report_graphics_attribute(1, 3), b"\x1b[?1;3S");
    assert_eq!(g.report_graphics_attribute(3, 1), b"\x1b[?3;1S");
}

#[test]
fn remap_follows_a_mapping_and_drops_missing_lines() {
    let mut g = Graphics::new();
    let a = anchor();
    run(&mut g, &a, &rgb_cmd("a=t,i=1", 8, 16));
    for row in [0u32, 1, 2] {
        run(
            &mut g,
            &Anchor { row, ..a },
            &format!("Ga=p,i=1,p={}", row + 1),
        );
    }
    g.remap_main(|l| (l != 101).then_some(l + 10));
    let mut lines: Vec<u64> = g.placements().iter().map(|p| p.line).collect();
    lines.sort_unstable();
    assert_eq!(lines, vec![110, 112]);
}
