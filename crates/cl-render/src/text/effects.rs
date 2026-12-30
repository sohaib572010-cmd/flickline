//! Per-pixel building blocks of the text rasterizer, spread over the CPU cores.

/// Runs `f(row, pixels)` for every row of `out`.
pub(super) fn par_rows<T: Send>(out: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    par_bands(out, width, |y0, band| {
        for (i, row) in band.chunks_mut(width).enumerate() {
            f(y0 + i, row);
        }
    });
}

/// Like [`par_rows`] with whole bands of rows: `f(first_row, pixels)`.
pub(super) fn par_bands<T: Send>(out: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    if width == 0 || out.is_empty() {
        return;
    }
    let rows = out.len() / width;
    let cores = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    // Below this the threads cost more than they save.
    let n = cores.min(out.len() / 40_000 + 1).min(rows);
    if n <= 1 {
        f(0, out);
        return;
    }
    let step = rows.div_ceil(n);
    std::thread::scope(|s| {
        let f = &f;
        let mut bands = out.chunks_mut(step * width).enumerate();
        let first = bands.next();
        for (i, band) in bands {
            s.spawn(move || f(i * step, band));
        }
        if let Some((_, band)) = first {
            f(0, band);
        }
    });
}

/// 1D squared distance transform (Felzenszwalb & Huttenlocher). `near[q]` is
/// the source position with the smallest distance.
fn edt_1d(f: &[f32], d: &mut [f32], near: &mut [u32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        loop {
            let vk = v[k];
            let s = ((f[q] + (q * q) as f32) - (f[vk] + (vk * vk) as f32)) / (2.0 * q as f32 - 2.0 * vk as f32);
            if s <= z[k] {
                if k > 0 {
                    k -= 1;
                    continue;
                }
                v[0] = q;
                z[1] = f32::INFINITY;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f32::INFINITY;
            break;
        }
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let vk = v[k];
        let dx = q as f32 - vk as f32;
        d[q] = dx * dx + f[vk];
        near[q] = vk as u32;
    }
}

/// For every pixel its distance to the shape in `mask` and the index of the
/// nearest covered pixel. Partly covered edge pixels push the edge by their
/// missing part, which keeps outlines as smooth as the letters.
pub(super) fn distance_field(mask: &[f32], w: usize, h: usize) -> Vec<(f32, u32)> {
    const FAR: f32 = 1e12;
    // Columns first, stored transposed so both passes read along memory.
    let mut cols = vec![(0f32, 0u32); w * h];
    par_bands(&mut cols, h, |x0, band| {
        let (mut f, mut d, mut near) = (vec![0f32; h], vec![0f32; h], vec![0u32; h]);
        let (mut v, mut z) = (vec![0usize; h], vec![0f32; h + 1]);
        for (i, col) in band.chunks_mut(h).enumerate() {
            let x = x0 + i;
            let mut any = false;
            for y in 0..h {
                let on = mask[y * w + x] > 0.02;
                any |= on;
                f[y] = if on { 0.0 } else { FAR };
            }
            if !any {
                col.fill((FAR, 0));
                continue;
            }
            edt_1d(&f, &mut d, &mut near, &mut v, &mut z);
            for y in 0..h {
                col[y] = (d[y], near[y]);
            }
        }
    });
    let mut out = vec![(0f32, 0u32); w * h];
    par_bands(&mut out, w, |y0, band| {
        let (mut f, mut d, mut near) = (vec![0f32; w], vec![0f32; w], vec![0u32; w]);
        let (mut v, mut z) = (vec![0usize; w], vec![0f32; w + 1]);
        for (i, row) in band.chunks_mut(w).enumerate() {
            let y = y0 + i;
            for x in 0..w {
                f[x] = cols[x * h + y].0;
            }
            edt_1d(&f, &mut d, &mut near, &mut v, &mut z);
            for x in 0..w {
                let nx = near[x] as usize;
                let seed = cols[nx * h + y].1 as usize * w + nx;
                row[x] = (d[x].sqrt() + 1.0 - mask[seed].min(1.0), seed as u32);
            }
        }
    });
    out
}

/// Three-pass box blur approximating a gaussian of `radius`.
pub(super) fn blur(mut a: Vec<f32>, w: usize, h: usize, radius: f32) -> Vec<f32> {
    let r = (radius / 1.7).round().max(0.0) as usize;
    if r == 0 || w == 0 || h == 0 {
        return a;
    }
    let n = (2 * r + 1) as f32;
    let mut b = vec![0f32; a.len()];
    for _ in 0..3 {
        par_rows(&mut b, w, |y, out| {
            let row = &a[y * w..(y + 1) * w];
            let mut acc: f32 = row[0] * r as f32 + (0..=r).map(|i| row[i.min(w - 1)]).sum::<f32>();
            for x in 0..w {
                out[x] = acc / n;
                acc += row[(x + r + 1).min(w - 1)] - row[x.saturating_sub(r)];
            }
        });
        // Columns: a running sum per column, row by row.
        par_bands(&mut a, w, |y0, band| {
            let row = |y: usize| &b[y * w..(y + 1) * w];
            let mut acc = vec![0f32; w];
            for i in 0..=2 * r {
                let y = (y0 + i).saturating_sub(r).min(h - 1);
                for (s, v) in acc.iter_mut().zip(row(y)) {
                    *s += v;
                }
            }
            for (i, out) in band.chunks_mut(w).enumerate() {
                let y = y0 + i;
                let (add, sub) = (row((y + r + 1).min(h - 1)), row(y.saturating_sub(r)));
                for x in 0..w {
                    out[x] = acc[x] / n;
                    acc[x] += add[x] - sub[x];
                }
            }
        });
    }
    a
}

/// Straight-alpha "over".
#[inline]
pub(super) fn over(dst: &mut [f32; 4], c: [f32; 3], a_src: f32) {
    if a_src <= 0.0 {
        return;
    }
    let k = dst[3] * (1.0 - a_src);
    let a = a_src + k;
    for i in 0..3 {
        dst[i] = (c[i] * a_src + dst[i] * k) / a;
    }
    dst[3] = a;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_nearest_pixels() {
        let mut m = vec![0.0; 25];
        m[12] = 1.0;
        let d = distance_field(&m, 5, 5);
        assert_eq!(d[12], (0.0, 12));
        assert!((d[13].0 - 1.0).abs() < 1e-5 && d[13].1 == 12);
        assert!((d[0].0 - 8f32.sqrt()).abs() < 1e-4);
        // A half covered pixel moves the edge by half a pixel.
        m[13] = 0.5;
        assert!((distance_field(&m, 5, 5)[14].0 - 1.5).abs() < 1e-5);
    }

    #[test]
    fn blur_is_the_same_in_bands_and_keeps_the_sum() {
        let (w, h) = (500, 400);
        let mut m = vec![0f32; w * h];
        for y in 150..250 {
            for x in 200..300 {
                m[y * w + x] = 1.0;
            }
        }
        let b = blur(m.clone(), w, h, 20.0);
        let (s0, s1): (f64, f64) = (m.iter().map(|v| f64::from(*v)).sum(), b.iter().map(|v| f64::from(*v)).sum());
        assert!((s0 - s1).abs() / s0 < 0.01, "{s0} {s1}");
        for y in 0..h {
            assert!((b[y * w + 250] - b[(h - 1 - y) * w + 250]).abs() < 2e-3, "row {y}");
        }
    }
}
