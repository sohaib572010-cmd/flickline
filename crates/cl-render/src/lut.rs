//! `.cube` LUT parsing (sizes 2..=65) and writing.

use crate::provider::Lut3d;
use std::fmt::Write as _;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CubeError {
    #[error("missing LUT_3D_SIZE")]
    NoSize,
    #[error("unsupported LUT size {0}")]
    BadSize(u32),
    #[error("expected {expected} entries, found {found}")]
    Count { expected: usize, found: usize },
    #[error("bad number on line {0}")]
    Number(usize),
}

pub fn parse_cube(text: &str) -> Result<Lut3d, CubeError> {
    let mut size = 0u32;
    let mut dmin = [0.0f32; 3];
    let mut dmax = [1.0f32; 3];
    let mut data = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("TITLE") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else { continue };
        match first {
            "LUT_3D_SIZE" => {
                size = parts.next().and_then(|v| v.parse().ok()).ok_or(CubeError::Number(i + 1))?;
                if !(2..=65).contains(&size) {
                    return Err(CubeError::BadSize(size));
                }
                data.reserve((size * size * size) as usize);
            }
            "DOMAIN_MIN" | "DOMAIN_MAX" => {
                let v: Vec<f32> = parts.filter_map(|p| p.parse().ok()).collect();
                if v.len() == 3 {
                    let t = if first == "DOMAIN_MIN" { &mut dmin } else { &mut dmax };
                    t.copy_from_slice(&v);
                }
            }
            "LUT_1D_SIZE" | "LUT_1D_INPUT_RANGE" | "LUT_3D_INPUT_RANGE" => {}
            _ => {
                let r: f32 = first.parse().map_err(|_| CubeError::Number(i + 1))?;
                let g: f32 = parts.next().and_then(|v| v.parse().ok()).ok_or(CubeError::Number(i + 1))?;
                let b: f32 = parts.next().and_then(|v| v.parse().ok()).ok_or(CubeError::Number(i + 1))?;
                let n = |v: f32, k: usize| (v - dmin[k]) / (dmax[k] - dmin[k]).max(1e-6);
                data.push([n(r, 0), n(g, 1), n(b, 2)]);
            }
        }
    }
    if size == 0 {
        return Err(CubeError::NoSize);
    }
    let expected = (size * size * size) as usize;
    if data.len() != expected {
        return Err(CubeError::Count { expected, found: data.len() });
    }
    Ok(Lut3d { size, data })
}

pub fn write_cube(title: &str, lut: &Lut3d) -> String {
    let mut s =
        format!("TITLE \"{title}\"\nLUT_3D_SIZE {}\nDOMAIN_MIN 0.0 0.0 0.0\nDOMAIN_MAX 1.0 1.0 1.0\n", lut.size);
    for c in &lut.data {
        let _ = writeln!(s, "{:.6} {:.6} {:.6}", c[0], c[1], c[2]);
    }
    s
}

/// Identity LUT.
pub fn identity(size: u32) -> Lut3d {
    let n = size as usize;
    let mut data = Vec::with_capacity(n * n * n);
    let k = (size - 1).max(1) as f32;
    for b in 0..size {
        for g in 0..size {
            for r in 0..size {
                data.push([r as f32 / k, g as f32 / k, b as f32 / k]);
            }
        }
    }
    Lut3d { size, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let l = identity(3);
        let t = write_cube("id", &l);
        let back = parse_cube(&t).unwrap();
        assert_eq!(back.size, 3);
        assert_eq!(back.data.len(), 27);
        assert!((back.data[26][0] - 1.0).abs() < 1e-6);
        assert!(matches!(parse_cube("1 2 3"), Err(CubeError::NoSize)));
        assert!(matches!(parse_cube("LUT_3D_SIZE 2\n0 0 0\n"), Err(CubeError::Count { .. })));
        assert!(matches!(parse_cube("LUT_3D_SIZE 99\n"), Err(CubeError::BadSize(99))));
    }
}
