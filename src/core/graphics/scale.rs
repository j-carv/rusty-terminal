//! Image scaling: a rectangle of an RGBA image resampled to a pixel size, returned as
//! premultiplied BGRA (what GDI's alpha blending wants).
//!
//! Shrinking averages the source pixels each output pixel covers (area filter, so thin
//! lines do not vanish); enlarging interpolates linearly between pixel centres. Both are
//! separable and run one source row at a time, so the working memory is a few output rows,
//! not an image-sized buffer.

/// For every output coordinate: the first source index and the weights of the following ones.
struct Taps {
    start: Vec<usize>,
    offset: Vec<usize>,
    weight: Vec<f32>,
}

impl Taps {
    fn new(src_len: usize, dst_len: usize) -> Taps {
        let mut t = Taps {
            start: Vec::with_capacity(dst_len),
            offset: Vec::with_capacity(dst_len + 1),
            weight: Vec::new(),
        };
        let scale = src_len as f32 / dst_len as f32;
        for i in 0..dst_len {
            t.offset.push(t.weight.len());
            if dst_len < src_len {
                let (lo, hi) = (i as f32 * scale, (i + 1) as f32 * scale);
                let first = lo.floor() as usize;
                let last = ((hi.ceil() as usize).min(src_len)).max(first + 1);
                t.start.push(first);
                for k in first..last {
                    let overlap = hi.min((k + 1) as f32) - lo.max(k as f32);
                    t.weight.push(overlap.max(0.0) / scale);
                }
            } else {
                let c = (i as f32 + 0.5) * scale - 0.5;
                let k0 = c.floor();
                let frac = c - k0;
                let a = (k0.max(0.0) as usize).min(src_len - 1);
                let b = ((k0 + 1.0).max(0.0) as usize).min(src_len - 1);
                t.start.push(a);
                if b == a {
                    t.weight.push(1.0);
                } else {
                    t.weight.push(1.0 - frac);
                    t.weight.push(frac);
                }
            }
        }
        t.offset.push(t.weight.len());
        t
    }

    fn taps(&self, i: usize) -> (usize, &[f32]) {
        (
            self.start[i],
            &self.weight[self.offset[i]..self.offset[i + 1]],
        )
    }
}

/// Resamples the `(x, y, w, h)` rectangle of the `iw` x `ih` RGBA image `rgba` to `dw` x `dh`
/// pixels. The result is `dw * dh * 4` bytes of premultiplied B, G, R, A, top row first.
/// A rectangle that is empty or outside the image, or a zero target, gives an empty vector.
pub fn resample_bgra(
    rgba: &[u8],
    (iw, ih): (u32, u32),
    (x, y, w, h): (u32, u32, u32, u32),
    (dw, dh): (u32, u32),
) -> Vec<u8> {
    let (iw, ih) = (iw as usize, ih as usize);
    let (x, y) = (x as usize, y as usize);
    let w = (w as usize).min(iw.saturating_sub(x));
    let h = (h as usize).min(ih.saturating_sub(y));
    let (dw, dh) = (dw as usize, dh as usize);
    if w == 0 || h == 0 || dw == 0 || dh == 0 || rgba.len() < iw * ih * 4 {
        return Vec::new();
    }
    let xs = Taps::new(w, dw);
    let ys = Taps::new(h, dh);
    let mut out = vec![0u8; dw * dh * 4];
    // Horizontally resampled rows (premultiplied floats) still needed by later output rows.
    let mut window: Vec<(usize, Vec<f32>)> = Vec::new();
    let mut src_row = vec![0f32; w * 4];
    for oy in 0..dh {
        let (first, weights) = ys.taps(oy);
        window.retain(|(r, _)| *r >= first);
        for k in 0..weights.len() {
            let r = first + k;
            if !window.iter().any(|(wr, _)| *wr == r) {
                let line = &rgba[((y + r) * iw + x) * 4..((y + r) * iw + x + w) * 4];
                premultiply(line, &mut src_row);
                window.push((r, horizontal(&src_row, &xs, dw)));
            }
        }
        let dst = &mut out[oy * dw * 4..(oy + 1) * dw * 4];
        let mut acc = vec![0f32; dw * 4];
        for (k, &wt) in weights.iter().enumerate() {
            if let Some((_, row)) = window.iter().find(|(r, _)| *r == first + k) {
                for (a, v) in acc.iter_mut().zip(row) {
                    *a += wt * v;
                }
            }
        }
        for (px, a) in dst.chunks_exact_mut(4).zip(acc.chunks_exact(4)) {
            let alpha = crate::core::clamp_to(a[3], 0.0, 255.0);
            // Premultiplied colors never exceed alpha; rounding noise is clamped.
            px[0] = crate::core::clamp_to(a[2] + 0.5, 0.0, alpha.ceil()) as u8;
            px[1] = crate::core::clamp_to(a[1] + 0.5, 0.0, alpha.ceil()) as u8;
            px[2] = crate::core::clamp_to(a[0] + 0.5, 0.0, alpha.ceil()) as u8;
            px[3] = (alpha + 0.5) as u8;
        }
    }
    out
}

fn premultiply(line: &[u8], out: &mut [f32]) {
    for (px, o) in line.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = f32::from(px[3]);
        let k = a / 255.0;
        o[0] = f32::from(px[0]) * k;
        o[1] = f32::from(px[1]) * k;
        o[2] = f32::from(px[2]) * k;
        o[3] = a;
    }
}

fn horizontal(src: &[f32], xs: &Taps, dw: usize) -> Vec<f32> {
    let mut out = vec![0f32; dw * 4];
    for ox in 0..dw {
        let (first, weights) = xs.taps(ox);
        let mut acc = [0f32; 4];
        for (k, &wt) in weights.iter().enumerate() {
            let s = &src[(first + k) * 4..(first + k) * 4 + 4];
            acc[0] += wt * s[0];
            acc[1] += wt * s[1];
            acc[2] += wt * s[2];
            acc[3] += wt * s[3];
        }
        out[ox * 4..ox * 4 + 4].copy_from_slice(&acc);
    }
    out
}

/// Straight RGBA to premultiplied BGRA at the same size (no scaling).
pub fn premultiply_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        let a = u32::from(px[3]);
        let m = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
        out.extend_from_slice(&[m(px[2]), m(px[1]), m(px[0]), px[3]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        px.iter()
            .copied()
            .cycle()
            .take((w * h * 4) as usize)
            .collect()
    }

    #[test]
    fn same_size_is_the_identity_with_bgra_order() {
        let src: Vec<u8> = (0..4 * 3 * 4).map(|i| (i * 7) as u8 | 0x80).collect();
        let mut opaque = src.clone();
        for px in opaque.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let out = resample_bgra(&opaque, (4, 3), (0, 0, 4, 3), (4, 3));
        for (o, s) in out.chunks_exact(4).zip(opaque.chunks_exact(4)) {
            assert_eq!([o[2], o[1], o[0], o[3]], [s[0], s[1], s[2], s[3]]);
        }
    }

    #[test]
    fn a_solid_color_stays_solid_at_any_size() {
        let src = solid(7, 5, [200, 100, 50, 255]);
        for (dw, dh) in [(1, 1), (3, 2), (7, 5), (20, 13), (100, 3)] {
            let out = resample_bgra(&src, (7, 5), (0, 0, 7, 5), (dw, dh));
            assert_eq!(out.len(), (dw * dh * 4) as usize);
            assert!(out.chunks_exact(4).all(|p| p[0].abs_diff(50) <= 1
                && p[1].abs_diff(100) <= 1
                && p[2].abs_diff(200) <= 1
                && p[3] == 255));
        }
    }

    #[test]
    fn shrinking_averages_and_premultiplies() {
        // Left pixel opaque white, right pixel fully transparent: the average is half
        // transparent white, premultiplied (128, 128, 128, 128).
        let src = [255, 255, 255, 255, 0, 0, 0, 0];
        let out = resample_bgra(&src, (2, 1), (0, 0, 2, 1), (1, 1));
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|&b| b.abs_diff(128) <= 1), "{out:?}");
    }

    #[test]
    fn a_source_rectangle_selects_a_part() {
        let mut src = solid(4, 4, [0, 0, 255, 255]);
        for y in 0..2 {
            for x in 0..2 {
                src[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let out = resample_bgra(&src, (4, 4), (0, 0, 2, 2), (2, 2));
        assert!(out.chunks_exact(4).all(|p| p[2] == 255 && p[0] == 0));
        let out = resample_bgra(&src, (4, 4), (2, 2, 99, 99), (2, 2));
        assert!(out.chunks_exact(4).all(|p| p[0] == 255 && p[2] == 0));
    }

    #[test]
    fn degenerate_requests_give_nothing() {
        let src = solid(2, 2, [1, 2, 3, 4]);
        assert!(resample_bgra(&src, (2, 2), (0, 0, 0, 2), (2, 2)).is_empty());
        assert!(resample_bgra(&src, (2, 2), (5, 0, 2, 2), (2, 2)).is_empty());
        assert!(resample_bgra(&src, (2, 2), (0, 0, 2, 2), (0, 2)).is_empty());
        assert!(resample_bgra(&src[..4], (2, 2), (0, 0, 2, 2), (2, 2)).is_empty());
    }

    #[test]
    fn every_pixel_is_covered_when_enlarging() {
        let src = [10, 20, 30, 255, 200, 100, 50, 255];
        let out = resample_bgra(&src, (2, 1), (0, 0, 2, 1), (9, 3));
        assert_eq!(&out[..4], &[30, 20, 10, 255]);
        assert_eq!(&out[8 * 4..9 * 4], &[50, 100, 200, 255]);
    }
}
