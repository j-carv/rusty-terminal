#!/usr/bin/env python3
"""Generates src/core/graphics/tests/vectors.rs: zlib streams (stored, fixed and dynamic Huffman) and
PNG files of every color type / bit depth / interlace mode, each with the RGBA the decoder must produce.

    python3 -I scripts/graphics-vectors.py > src/core/graphics/tests/vectors.rs

The vectors are made with Python's zlib and a small PNG writer here; nothing is downloaded.
"""
import struct
import sys
import zlib


def hexs(b):
    return "".join("%02x" % x for x in b)


def lcg(n, seed=12345):
    out = bytearray()
    x = seed
    for _ in range(n):
        x = (x * 1103515245 + 12345) & 0x7FFFFFFF
        out.append((x >> 16) & 0xFF)
    return bytes(out)


def pattern_text(n):
    words = [b"rust", b"iron", b"ember", b"forge", b"patina", b"bevel", b"rivet"]
    out = bytearray()
    i = 0
    r = lcg(n)
    while len(out) < n:
        out += words[r[i % len(r)] % len(words)] + b" "
        i += 1
    return bytes(out[:n])


def zstream(data, level=9, strategy=zlib.Z_DEFAULT_STRATEGY):
    c = zlib.compressobj(level, zlib.DEFLATED, 15, 8, strategy)
    return c.compress(data) + c.flush()


def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def filter_line(kind, line, prev, bpp):
    out = bytearray()
    for i, x in enumerate(line):
        a = line[i - bpp] if i >= bpp else 0
        b = prev[i]
        c = prev[i - bpp] if i >= bpp else 0
        if kind == 0:
            p = 0
        elif kind == 1:
            p = a
        elif kind == 2:
            p = b
        elif kind == 3:
            p = (a + b) // 2
        else:
            p = paeth(a, b, c)
        out.append((x - p) & 0xFF)
    return bytes(out)


def pack_row(samples, depth):
    if depth == 16:
        return b"".join(struct.pack(">H", s) for s in samples)
    if depth == 8:
        return bytes(samples)
    out = bytearray()
    per = 8 // depth
    for i in range(0, len(samples), per):
        v = 0
        for k in range(per):
            s = samples[i + k] if i + k < len(samples) else 0
            v = (v << depth) | s
        out.append(v)
    return bytes(out)


ADAM7 = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]


def make_png(w, h, color, depth, pixels, interlace=False, palette=None, trns=None):
    """pixels[y][x] = tuple of samples (raw values of `depth` bits)."""
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[color]
    bpp = max(1, (channels * depth) // 8)
    raw = bytearray()
    passes = ADAM7 if interlace else [(0, 0, 1, 1)]
    k = 0
    for (x0, y0, dx, dy) in passes:
        xs = list(range(x0, w, dx))
        ys = list(range(y0, h, dy))
        if not xs or not ys:
            continue
        prev = bytes(len(pack_row([0] * (len(xs) * channels), depth)))
        for y in ys:
            samples = []
            for x in xs:
                samples += list(pixels[y][x])
            line = pack_row(samples, depth)
            kind = k % 5
            k += 1
            raw += bytes([kind]) + filter_line(kind, line, prev, bpp)
            prev = line
    out = b"\x89PNG\r\n\x1a\n"
    out += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, depth, color, 0, 0, 1 if interlace else 0))
    if palette:
        out += chunk(b"PLTE", bytes(sum(([r, g, b] for (r, g, b) in palette), [])))
    if trns is not None:
        out += chunk(b"tRNS", trns)
    z = zlib.compress(bytes(raw), 9)
    half = len(z) // 2
    out += chunk(b"IDAT", z[:half]) + chunk(b"IDAT", z[half:])
    out += chunk(b"IEND", b"")
    return out


def expect(w, h, color, depth, pixels, palette=None, trns=None):
    def scale(v):
        if depth == 16:
            return v >> 8
        if depth == 8:
            return v
        return v * 255 // ((1 << depth) - 1)

    out = bytearray()
    for y in range(h):
        for x in range(w):
            p = pixels[y][x]
            if color == 0:
                g = scale(p[0])
                a = 255
                if trns is not None and struct.unpack(">H", trns[:2])[0] == p[0]:
                    a = 0
                out += bytes([g, g, g, a])
            elif color == 2:
                a = 255
                if trns is not None and tuple(struct.unpack(">HHH", trns[:6])) == tuple(p):
                    a = 0
                out += bytes([scale(p[0]), scale(p[1]), scale(p[2]), a])
            elif color == 3:
                r, g, b = palette[p[0]]
                a = trns[p[0]] if trns is not None and p[0] < len(trns) else 255
                out += bytes([r, g, b, a])
            elif color == 4:
                g = scale(p[0])
                out += bytes([g, g, g, scale(p[1])])
            else:
                out += bytes([scale(p[0]), scale(p[1]), scale(p[2]), scale(p[3])])
    return bytes(out)


def grid(w, h, channels, depth, seed):
    r = lcg(w * h * channels * 2, seed)
    mx = (1 << depth) - 1
    px = []
    i = 0
    for y in range(h):
        row = []
        for x in range(w):
            s = []
            for c in range(channels):
                v = (r[i] << 8 | r[i + 1]) % (mx + 1)
                i += 2
                s.append(v)
            row.append(tuple(s))
        px.append(row)
    return px


def rust_bytes(name, b):
    return 'pub const %s: &str = "%s";\n' % (name, hexs(b))


def main():
    out = []
    out.append("// Generated by scripts/graphics-vectors.py; do not edit.\n")
    out.append("// Hex strings: zlib streams with the data they must inflate to, and PNG files with RGBA.\n\n")
    text = pattern_text(3000)
    noise = lcg(900)
    out.append(rust_bytes("TEXT_DYNAMIC", zstream(text, 9)))
    out.append(rust_bytes("TEXT_FIXED", zstream(text, 6, zlib.Z_FIXED)))
    out.append(rust_bytes("TEXT_STORED", zstream(text, 0)))
    out.append(rust_bytes("NOISE_ZLIB", zstream(noise, 9)))
    out.append(rust_bytes("EMPTY_ZLIB", zstream(b"", 9)))
    out.append(rust_bytes("RUN_ZLIB", zstream(b"a" * 70000, 9)))
    out.append("\n")
    cases = []
    cases.append(("GRAY8", 5, 4, 0, 8, grid(5, 4, 1, 8, 1), False, None, None))
    cases.append(("GRAY1", 11, 3, 0, 1, grid(11, 3, 1, 1, 2), False, None, None))
    cases.append(("GRAY2", 7, 3, 0, 2, grid(7, 3, 1, 2, 3), False, None, None))
    cases.append(("GRAY4", 9, 3, 0, 4, grid(9, 3, 1, 4, 4), False, None, None))
    cases.append(("GRAY16", 4, 4, 0, 16, grid(4, 4, 1, 16, 5), False, None, None))
    cases.append(("RGB8", 6, 5, 2, 8, grid(6, 5, 3, 8, 6), False, None, None))
    cases.append(("RGB16", 3, 3, 2, 16, grid(3, 3, 3, 16, 7), False, None, None))
    cases.append(("RGBA8", 5, 5, 6, 8, grid(5, 5, 4, 8, 8), False, None, None))
    cases.append(("RGBA16", 3, 4, 6, 16, grid(3, 4, 4, 16, 9), False, None, None))
    cases.append(("GRAYA8", 4, 5, 4, 8, grid(4, 5, 2, 8, 10), False, None, None))
    cases.append(("GRAYA16", 3, 3, 4, 16, grid(3, 3, 2, 16, 11), False, None, None))
    pal = [(10 * i, 255 - 11 * i, (37 * i) & 255) for i in range(16)]
    cases.append(("PAL8_TRNS", 6, 4, 3, 8, [[(v % 16,) for (v,) in row] for row in grid(6, 4, 1, 8, 12)], False, pal, bytes([0, 128, 255, 7])))
    cases.append(("PAL4", 9, 3, 3, 4, grid(9, 3, 1, 4, 13), False, pal, None))
    cases.append(("PAL1", 10, 2, 3, 1, grid(10, 2, 1, 1, 14), False, pal[:2], None))
    cases.append(("PAL2", 5, 2, 3, 2, grid(5, 2, 1, 2, 15), False, pal[:4], None))
    g = grid(4, 3, 1, 8, 16)
    cases.append(("GRAY8_KEY", 4, 3, 0, 8, g, False, None, struct.pack(">H", g[1][2][0])))
    c = grid(4, 3, 3, 8, 17)
    cases.append(("RGB8_KEY", 4, 3, 2, 8, c, False, None, struct.pack(">HHH", *c[2][1])))
    cases.append(("RGB8_ADAM7", 13, 11, 2, 8, grid(13, 11, 3, 8, 18), True, None, None))
    cases.append(("RGBA8_ADAM7", 3, 2, 6, 8, grid(3, 2, 4, 8, 19), True, None, None))
    cases.append(("GRAY4_ADAM7", 9, 9, 0, 4, grid(9, 9, 1, 4, 20), True, None, None))
    cases.append(("ONE_PIXEL", 1, 1, 6, 8, [[(1, 2, 3, 4)]], False, None, None))
    for (name, w, h, color, depth, px, inter, palette, trns) in cases:
        png = make_png(w, h, color, depth, px, inter, palette, trns)
        out.append("pub const PNG_%s: (&str, u32, u32, &str) = (\n    \"%s\",\n    %d,\n    %d,\n    \"%s\",\n);\n" % (name, hexs(png), w, h, hexs(expect(w, h, color, depth, px, palette, trns))))
    sys.stdout.write("".join(out))


main()
