//! Finds how one scan lies on top of another. Scans from the same glass have
//! the same scale, so only a turn and a shift are needed. Any turn works,
//! which is also what stitching pieces of a map will need.
use crate::raster::Gray;
use image::RgbImage;
use rayon::prelude::*;

/// Turn by `angle` radians, then shift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rigid {
    pub angle: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Rigid {
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let (s, c) = self.angle.sin_cos();
        (c * x - s * y + self.dx, s * x + c * y + self.dy)
    }

    fn fit(p: &[(Pt, Pt)]) -> Rigid {
        let n = p.len() as f64;
        let m = p.iter().fold([0.0; 4], |m, (a, b)| [m[0] + a.0 / n, m[1] + a.1 / n, m[2] + b.0 / n, m[3] + b.1 / n]);
        let (mut s, mut c) = (0.0, 0.0);
        for (a, b) in p {
            let (ax, ay, bx, by) = (a.0 - m[0], a.1 - m[1], b.0 - m[2], b.1 - m[3]);
            c += ax * bx + ay * by;
            s += ax * by - ay * bx;
        }
        let angle = s.atan2(c);
        let (s, c) = angle.sin_cos();
        Rigid { angle, dx: m[2] - (c * m[0] - s * m[1]), dy: m[3] - (s * m[0] + c * m[1]) }
    }

    fn error(&self, p: &(Pt, Pt)) -> f64 {
        let (x, y) = self.apply(p.0 .0, p.0 .1);
        ((x - p.1 .0).powi(2) + (y - p.1 .1).powi(2)).sqrt()
    }
}

type Pt = (f64, f64);

/// Recognizable spots in a scan, in full-size pixel positions.
pub struct Spots {
    pts: Vec<Pt>,
    codes: Vec<[u64; 4]>,
}

pub fn spots(img: &RgbImage, dpi: f32) -> Spots {
    let f = (dpi / 130.0).max(1.0);
    let g = Gray::shrunk(img, f).box_blur(1);
    let (w, h) = (g.w, g.h);
    // Corners: the smaller eigenvalue of the local gradient spread.
    let grad = |fx: &(dyn Fn(isize, isize) -> f32 + Sync)| {
        let px = (0..w * h).into_par_iter().map(|i| fx((i % w) as isize, (i / w) as isize)).collect();
        Gray { w, h, px }.box_blur(3)
    };
    let gx = |x, y| g.at(x + 1, y) - g.at(x - 1, y);
    let gy = |x, y| g.at(x, y + 1) - g.at(x, y - 1);
    let xx = grad(&|x, y| gx(x, y) * gx(x, y));
    let yy = grad(&|x, y| gy(x, y) * gy(x, y));
    let xy = grad(&|x, y| gx(x, y) * gy(x, y));
    let score: Vec<f32> = (0..w * h)
        .map(|i| {
            let (a, b, c) = (xx.px[i], yy.px[i], xy.px[i]);
            (a + b) / 2.0 - (((a - b) / 2.0).powi(2) + c * c).sqrt()
        })
        .collect();
    let score = Gray { w, h, px: score };
    const EDGE: isize = 22;
    const CELL: usize = 60;
    let mut found = Vec::new();
    for cy in 0..h.div_ceil(CELL) {
        for cx in 0..w.div_ceil(CELL) {
            let mut c = Vec::new();
            for y in cy * CELL..((cy + 1) * CELL).min(h) {
                for x in cx * CELL..((cx + 1) * CELL).min(w) {
                    let (xi, yi) = (x as isize, y as isize);
                    let s = score.px[y * w + x];
                    if s < 15.0 || xi < EDGE || yi < EDGE || xi >= w as isize - EDGE || yi >= h as isize - EDGE {
                        continue;
                    }
                    let top = (-2..=2).all(|dy| (-2..=2).all(|dx| (dx, dy) == (0, 0) || score.at(xi + dx, yi + dy) < s));
                    if top {
                        c.push((s, xi, yi));
                    }
                }
            }
            c.sort_by(|a, b| b.0.total_cmp(&a.0));
            found.extend(c.into_iter().take(14));
        }
    }
    let pattern = pattern();
    let smooth = g.box_blur(2);
    let codes = found
        .par_iter()
        .map(|&(_, x, y)| {
            // Direction from the centre to the brightness centroid.
            let (mut mx, mut my) = (0.0f32, 0.0f32);
            for dy in -14isize..=14 {
                for dx in -14isize..=14 {
                    if dx * dx + dy * dy <= 196 {
                        let v = g.at(x + dx, y + dy);
                        mx += dx as f32 * v;
                        my += dy as f32 * v;
                    }
                }
            }
            let (s, c) = my.atan2(mx).sin_cos();
            let at = |p: (f32, f32)| smooth.at(x + (c * p.0 - s * p.1).round() as isize, y + (s * p.0 + c * p.1).round() as isize);
            let mut code = [0u64; 4];
            for (i, (a, b)) in pattern.iter().enumerate() {
                if at(*a) < at(*b) {
                    code[i / 64] |= 1 << (i % 64);
                }
            }
            code
        })
        .collect();
    let sub = |x: isize, y: isize, dx: isize, dy: isize| {
        let (a, b, c) = (score.at(x - dx, y - dy), score.at(x, y), score.at(x + dx, y + dy));
        let d = a - 2.0 * b + c;
        if d.abs() < 1e-6 { 0.0 } else { (0.5 * (a - c) / d).clamp(-0.5, 0.5) }
    };
    let pts = found
        .iter()
        .map(|&(_, x, y)| {
            let fx = (x as f32 + sub(x, y, 1, 0) + 0.5) * f - 0.5;
            let fy = (y as f32 + sub(x, y, 0, 1) + 0.5) * f - 0.5;
            (fx as f64, fy as f64)
        })
        .collect();
    Spots { pts, codes }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn pattern() -> Vec<((f32, f32), (f32, f32))> {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let mut p = || loop {
        // Sum of two uniforms: more tests near the middle.
        let q = ((r.unit() + r.unit() - 1.0) * 15.0, (r.unit() + r.unit() - 1.0) * 15.0);
        if q.0 * q.0 + q.1 * q.1 < 210.0 {
            return q;
        }
    };
    (0..256).map(|_| (p(), p())).collect()
}

/// How `a` maps onto `b`, and how many spots agree. See `align_with`.
pub fn align(a: &Spots, b: &Spots, dpi: f32, keep_a: impl Fn(Pt) -> bool, keep_b: impl Fn(Pt) -> bool) -> Option<(Rigid, usize)> {
    align_with(a, b, dpi, keep_a, keep_b).map(|(t, p)| (t, p.len()))
}

/// How `a` maps onto `b`, using only spots `keep_a`/`keep_b` accept.
/// Returns the transform and the matched spots that agree with it.
pub fn align_with(a: &Spots, b: &Spots, dpi: f32, keep_a: impl Fn(Pt) -> bool, keep_b: impl Fn(Pt) -> bool) -> Option<(Rigid, Vec<(Pt, Pt)>)> {
    let ia: Vec<usize> = (0..a.pts.len()).filter(|&i| keep_a(a.pts[i])).collect();
    let ib: Vec<usize> = (0..b.pts.len()).filter(|&i| keep_b(b.pts[i])).collect();
    let dist = |x: &[u64; 4], y: &[u64; 4]| (0..4).map(|i| (x[i] ^ y[i]).count_ones()).sum::<u32>();
    let pairs: Vec<(Pt, Pt)> = ia
        .par_iter()
        .filter_map(|&i| {
            let (mut best, mut second, mut at) = (u32::MAX, u32::MAX, 0);
            for &j in &ib {
                let d = dist(&a.codes[i], &b.codes[j]);
                if d < best {
                    second = best;
                    best = d;
                    at = j;
                } else if d < second {
                    second = d;
                }
            }
            (best < 64 && (best as f32) < 0.8 * second as f32).then(|| (a.pts[i], b.pts[at]))
        })
        .collect();
    if pairs.len() < 12 {
        return None;
    }
    // Try many pairs of matches and keep the turn and shift most others agree with.
    let tol = dpi as f64 / 75.0;
    let mut r = Rng(42);
    let tries: Vec<(usize, usize)> = (0..4000).map(|_| ((r.next() % pairs.len() as u64) as usize, (r.next() % pairs.len() as u64) as usize)).collect();
    let agree = |t: &Rigid, tol: f64| pairs.iter().filter(|p| t.error(p) < tol).count();
    let (mut t, _) = tries
        .par_iter()
        .filter_map(|&(i, j)| {
            let (p, q) = (pairs[i], pairs[j]);
            let la = ((p.0 .0 - q.0 .0).powi(2) + (p.0 .1 - q.0 .1).powi(2)).sqrt();
            let lb = ((p.1 .0 - q.1 .0).powi(2) + (p.1 .1 - q.1 .1).powi(2)).sqrt();
            if la < dpi as f64 || (la - lb).abs() > 2.0 * tol {
                return None;
            }
            let t = Rigid::fit(&[p, q]);
            Some((t, agree(&t, tol)))
        })
        .max_by_key(|t| t.1)?;
    for k in [1.0, 0.7, 0.5, 0.5] {
        let ok: Vec<_> = pairs.iter().filter(|p| t.error(p) < tol * k).copied().collect();
        if ok.len() < 12 {
            return None;
        }
        t = Rigid::fit(&ok);
    }
    let same: Vec<_> = pairs.iter().filter(|p| t.error(p) < tol * 0.5).copied().collect();
    (same.len() >= 20).then_some((t, same))
}
