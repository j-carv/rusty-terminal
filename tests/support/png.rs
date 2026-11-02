//! Test data for the inline-image tests: a PNG written by hand (8-bit RGB, stored deflate
//! blocks, so no encoder is needed) and base64, as the kitty graphics protocol takes it.
//! Independent of the decoder under test.

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend(crc32(&body).to_be_bytes());
}

/// A `w` x `h` PNG filled with one colour.
pub fn solid_png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut raw = Vec::new();
    let row: Vec<u8> = rgb.iter().copied().cycle().take(w as usize * 3).collect();
    for _ in 0..h {
        raw.push(0); // filter: none
        raw.extend_from_slice(&row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len())); // final flag, stored block
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend(adler32(&raw).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &z);
    png_chunk(&mut out, b"IEND", &[]);
    out
}

pub fn base64(data: &[u8]) -> String {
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

/// The VT bytes that show the three things the image tests check, at the default 120 x 30
/// grid: a kitty PNG over the text (12 x 4 cells from row 3, column 3, 1-based), a kitty PNG
/// under the text (`z = -1`, 8 x 3 cells from row 3, column 30) with "XXXX" written on it, and a
/// sixel of two bands of 40 green columns, 12 pixels high, from row 12, column 3.
pub fn image_feed() -> Vec<u8> {
    let red = base64(&solid_png(4, 4, [255, 0, 0]));
    let blue = base64(&solid_png(4, 4, [0, 0, 255]));
    format!(
        "\x1b[3;3H\x1b_Ga=T,f=100,c=12,r=4;{red}\x1b\\\
         \x1b[3;30H\x1b_Ga=T,f=100,c=8,r=3,z=-1;{blue}\x1b\\\
         \x1b[4;31HXXXX\
         \x1b[12;3H\x1bPq#0;2;0;100;0#0!40~-#0!40~\x1b\\"
    )
    .into_bytes()
}
