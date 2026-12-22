//! Finds the fold between the two pages of an upright spread.
use crate::raster::Gray;
use image::RgbImage;

/// Where the fold crosses each row, in full-size pixels. It may lean or bow a little.
#[derive(Clone, Debug)]
pub struct Spine {
    c: [f64; 3],
    h: f64,
}

impl Spine {
    pub fn at(&self, y: f64) -> f64 {
        let t = y / self.h - 0.5;
        self.c[0] + self.c[1] * t + self.c[2] * t * t
    }
}

const TILES: usize = 28;

pub fn find(img: &RgbImage, dpi: f32) -> Option<Spine> {
    let f = (dpi / 120.0).max(1.0);
    let g = Gray::shrunk(img, f);
    let w = g.w;
    // Average brightness across each band of rows, then its left-to-right change.
    let bands: Vec<Vec<f32>> = (0..TILES)
        .map(|t| {
            let (a, b) = (t * g.h / TILES, (t + 1) * g.h / TILES);
            (0..w).map(|x| (a..b).map(|y| g.px[y * w + x]).sum::<f32>() / (b - a) as f32).collect()
        })
        .collect();
    let step = |b: &[f32], x: usize| b[(x + 2).min(w - 1)] - b[x.saturating_sub(2)];
    let mut best = (0.0f32, 0usize, 1.0f32);
    for x in w / 5..w * 4 / 5 {
        for sign in [1.0f32, -1.0] {
            // The fold runs the full height, always the same way round; picture edges don't.
            let (mut hits, mut dark) = (0.0, 0.0);
            for b in &bands {
                let s = (x - 5..=x + 5).map(|x| sign * step(b, x)).fold(f32::MIN, f32::max);
                hits += (s / 14.0).clamp(0.0, 1.0);
                let m = b[x - 5..=x + 5].iter().copied().fold(f32::MAX, f32::min);
                dark += 1.0 - m / 255.0;
            }
            let n = TILES as f32;
            let score = hits / n + 0.35 * dark / n;
            if score > best.0 && hits / n > 0.6 {
                best = (score, x, sign);
            }
        }
    }
    let (_, x, sign) = best;
    if x == 0 {
        return None;
    }
    let mut pts: Vec<(f64, f64)> = bands
        .iter()
        .enumerate()
        .filter_map(|(t, b)| {
            let xs = x.saturating_sub(12).max(3)..(x + 13).min(w - 3);
            let at = xs.max_by(|&p, &q| (sign * step(b, p)).total_cmp(&(sign * step(b, q))))?;
            (sign * step(b, at) > 8.0).then(|| {
                let y = (t as f64 + 0.5) / TILES as f64 - 0.5;
                (y, (at as f64 + 0.5) * f as f64)
            })
        })
        .collect();
    let mut c = fit(&pts)?;
    for tol in [6.0, 3.0] {
        let e = |p: &(f64, f64)| (c[0] + c[1] * p.0 + c[2] * p.0 * p.0 - p.1).abs();
        let keep: Vec<_> = pts.iter().filter(|p| e(p) < tol * f as f64).copied().collect();
        if keep.len() < TILES / 3 {
            break;
        }
        pts = keep;
        c = fit(&pts)?;
    }
    Some(Spine { c, h: img.height() as f64 })
}

/// Least-squares parabola.
fn fit(p: &[(f64, f64)]) -> Option<[f64; 3]> {
    if p.len() < 5 {
        return None;
    }
    let mut m = [[0f64; 4]; 3];
    for &(t, x) in p {
        let v = [1.0, t, t * t];
        for i in 0..3 {
            (0..3).for_each(|j| m[i][j] += v[i] * v[j]);
            m[i][3] += v[i] * x;
        }
    }
    for i in 0..3 {
        if m[i][i].abs() < 1e-9 {
            return None;
        }
        for r in 0..3 {
            if r != i {
                let k = m[r][i] / m[i][i];
                (0..4).for_each(|c| m[r][c] -= k * m[i][c]);
            }
        }
    }
    Some([m[0][3] / m[0][0], m[1][3] / m[1][1], m[2][3] / m[2][2]])
}
