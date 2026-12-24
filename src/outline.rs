//! Where a scan is, found from where it isn't. Whatever is calm and even from
//! the ends of the glass inward is most likely lid, or the dark of a room with
//! the lid open. What that leaves shows roughly where the thing on the glass
//! lies, and long straight edges around it say exactly. Black, gray or white
//! behind makes no difference. An aid: a good guess, not a certain answer.

use image::{imageops, RgbImage};
use rayon::prelude::*;

use crate::page::PageBox;

type Rgb = [f32; 3];

fn apart(a: Rgb, b: Rgb) -> f32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f32::max)
}

struct Small {
    w: usize,
    h: usize,
    px: Vec<Rgb>,
}

/// One side seen from outside: how far in its edge is, and how much of its length shows one.
#[derive(Clone, Copy, Debug)]
struct Side {
    at: usize,
    share: f32,
    real: bool,
}

/// The box around whatever is on the glass, whatever is behind it. `None` if
/// nothing stands out or it fills the glass.
pub fn find_outline(scan: &RgbImage, dpi: Option<f32>) -> Option<PageBox> {
    let dpi = dpi.unwrap_or((scan.width().max(scan.height()) as f32 / 11.0).clamp(75.0, 1200.0));
    // Half a millimetre to a pixel.
    let f = dpi / 50.8;
    let (w, h) = ((scan.width() as f32 / f) as usize, (scan.height() as f32 / f) as usize);
    if w < 80 || h < 80 {
        return None;
    }
    let t = imageops::thumbnail(scan, w as u32, h as u32);
    let s = Small { w, h, px: t.pixels().map(|p| p.0.map(f32::from)).collect() };
    let thing = rest(&s);
    let best = |angles: Vec<f32>| {
        angles.into_par_iter().filter_map(|a| sides(&s, &thing, a).map(|(q, score)| (a, q, score))).max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.abs().total_cmp(&a.0.abs())))
    };
    let (a, ..) = best((-16..=16).map(|i| i as f32 * 0.25).collect())?;
    let (a, q, _) = best((-4..=4).map(|i| a + i as f32 * 0.05).collect())?;
    let (l, t, r, b) = (q[0].at as f64, q[1].at as f64, w as f64 - q[2].at as f64, h as f64 - q[3].at as f64);
    if r - l < 30.0 || b - t < 30.0 {
        return None;
    }
    // Worth it? At least 3 mm off somewhere, or visibly crooked.
    if q.iter().all(|s| s.at < 6) && a.abs() < 0.5 {
        return None;
    }
    // A picture that fills the glass has lines too. But beyond the real edge there's next to nothing.
    let (sin, cos) = a.to_radians().sin_cos();
    let (mut calm, mut all) = (0, 0);
    for (i, thing) in thing.iter().enumerate() {
        let (x, y) = ((i % w) as f32 + 0.5 - w as f32 / 2.0, (i / w) as f32 + 0.5 - h as f32 / 2.0);
        let (u, v) = ((x * cos + y * sin + w as f32 / 2.0) as f64, (y * cos - x * sin + h as f32 / 2.0) as f64);
        if u < l - 2.0 || u > r + 2.0 || v < t - 2.0 || v > b + 2.0 {
            all += 1;
            calm += !*thing as usize;
        }
    }
    if (calm as f32) < 0.75 * all as f32 {
        return None;
    }
    let k = (scan.width() as f64 / w as f64, scan.height() as f64 / h as f64);
    let angle = if a.abs() < 0.12 { 0.0 } else { (a as f64).to_radians() };
    let (mx, my) = ((l + r - w as f64) / 2.0, (t + b - h as f64) / 2.0);
    let (sin, cos) = angle.sin_cos();
    Some(PageBox {
        x: (w as f64 / 2.0 + mx * cos - my * sin) * k.0,
        y: (h as f64 / 2.0 + mx * sin + my * cos) * k.1,
        w: (r - l) * k.0,
        h: (b - t) * k.1,
        angle,
    })
}

/// What's left after spreading inward from the ends of the glass through everything calm.
fn rest(s: &Small) -> Vec<bool> {
    let (w, h) = (s.w, s.h);
    // Calm: hardly any difference within a millimetre and a half.
    let calm: Vec<bool> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let (x0, x1, y0, y1) = (x.saturating_sub(1), (x + 1).min(w - 1), y.saturating_sub(1), (y + 1).min(h - 1));
            let (mut lo, mut hi) = ([255f32; 3], [0f32; 3]);
            for v in y0..=y1 {
                for u in x0..=x1 {
                    for c in 0..3 {
                        lo[c] = lo[c].min(s.px[v * w + u][c]);
                        hi[c] = hi[c].max(s.px[v * w + u][c]);
                    }
                }
            }
            apart(lo, hi) < 9.0
        })
        .collect();
    let mut thing = vec![true; w * h];
    let mut stack: Vec<usize> = (0..w * h).filter(|i| calm[*i] && (i % w < 3 || i % w + 3 >= w || i / w < 3 || i / w + 3 >= h)).collect();
    stack.iter().for_each(|i| thing[*i] = false);
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        for n in [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten() {
            if thing[n] && calm[n] && apart(s.px[i], s.px[n]) < 4.0 {
                thing[n] = false;
                stack.push(n);
            }
        }
    }
    // Dust, creases and the bare outline of something calm don't count: at least 3 mm across.
    let sum = |v: &[bool]| {
        let mut t = vec![0u32; (w + 1) * (h + 1)];
        for y in 0..h {
            for x in 0..w {
                t[(y + 1) * (w + 1) + x + 1] = v[y * w + x] as u32 + t[y * (w + 1) + x + 1] + t[(y + 1) * (w + 1) + x] - t[y * (w + 1) + x];
            }
        }
        t
    };
    let t = sum(&thing);
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let (x0, x1, y0, y1) = (x.saturating_sub(3), (x + 4).min(w), y.saturating_sub(3), (y + 4).min(h));
            let n = t[y1 * (w + 1) + x1] + t[y0 * (w + 1) + x0] - t[y0 * (w + 1) + x1] - t[y1 * (w + 1) + x0];
            n as usize * 10 > (x1 - x0) * (y1 - y0) * 8
        })
        .collect()
}

/// With the scan turned back by `deg`, the four sides (left, top, right, bottom) and how sure they are.
fn sides(s: &Small, thing: &[bool], deg: f32) -> Option<([Side; 4], f32)> {
    let (w, h) = (s.w, s.h);
    let (sin, cos) = deg.to_radians().sin_cos();
    let mid = (w as f32 / 2.0, h as f32 / 2.0);
    // Turned back; what comes from off the glass is nowhere.
    let from: Vec<usize> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 + 0.5 - mid.0, (i / w) as f32 + 0.5 - mid.1);
            let (u, v) = (mid.0 + x * cos - y * sin, mid.1 + x * sin + y * cos);
            if u >= 0.0 && v >= 0.0 && u < w as f32 && v < h as f32 { v as usize * w + u as usize } else { usize::MAX }
        })
        .collect();
    // Roughly where it lies: rows and columns with at least 5 mm of it.
    let mut rows = vec![0; h];
    let mut cols = vec![0; w];
    for (i, f) in from.iter().enumerate() {
        if *f != usize::MAX && thing[*f] {
            rows[i / w] += 1;
            cols[i % w] += 1;
        }
    }
    let ends = |v: &[i32]| Some((v.iter().position(|n| *n >= 10)?, v.iter().rposition(|n| *n >= 10)? + 1));
    let ((x0, x1), (y0, y1)) = (ends(&cols)?, ends(&rows)?);
    if x1 - x0 < 30 || y1 - y0 < 30 {
        return None;
    }
    let get = |x: usize, y: usize| from[y * w + x];
    // Pixel at `d` from the given side, `t` along it.
    let at = |k: usize, d: usize, t: usize| match k {
        0 => get(d, t),
        1 => get(t, d),
        2 => get(w - 1 - d, t),
        _ => get(t, h - 1 - d),
    };
    let rough = [x0, y0, w - x1, h - y1];
    let out: [Side; 4] = std::array::from_fn(|k| {
        let (a, b) = if k % 2 == 0 { (y0, y1) } else { (x0, x1) };
        let len = (b - a) as f32;
        // The edge may lie further out than what was left, if the thing is as calm as the lid there.
        let to = (rough[k] + 16).min(if k % 2 == 0 { w } else { h } - 30);
        let look = |d: usize| {
            let (mut step, mut inside, mut outside) = (0, 0, 0);
            // How long this stretch of edge is, and the gap since.
            let (mut run, mut gap) = (0, 0);
            for t in a..b {
                let mean = |r: std::ops::Range<usize>| {
                    let (mut m, mut n) = ([0f32; 3], 0f32);
                    for e in r {
                        let i = at(k, e, t);
                        if i != usize::MAX {
                            (0..3).for_each(|c| m[c] += s.px[i][c]);
                            n += 1.0;
                        }
                    }
                    (n > 1.0).then(|| m.map(|v| v / n))
                };
                if let (Some(p), Some(q)) = (mean(d.saturating_sub(3)..d), mean(d..d + 3)) {
                    // In the dark a smaller difference counts.
                    let light = p.iter().chain(&q).copied().fold(0.0, f32::max);
                    if apart(p, q) > 3.5 + light * 0.025 {
                        (run, gap) = (run + 1, 0);
                    } else {
                        gap += 1;
                    }
                } else {
                    gap += 1;
                }
                // Less than 5 mm at a time is the margin of some text.
                if gap > 2 || t + 1 == b {
                    step += if run >= 10 { run } else { 0 };
                    run = 0;
                }
                let i = at(k, d + 3, t);
                inside += (i != usize::MAX && thing[i]) as i32;
                let i = at(k, d.saturating_sub(4), t);
                outside += (i != usize::MAX && thing[i]) as i32;
            }
            // With the thing on both sides it's a line in the picture.
            (if outside as f32 > 0.5 * len { 0.0 } else { step as f32 / len }, inside as f32 / len)
        };
        let seen: Vec<(f32, f32)> = (0..to + 2).map(|d| if d < 3 { (0.0, 0.0) } else { look(d) }).collect();
        if rough[k] < 6 {
            return Side { at: 0, share: 0.0, real: false };
        }
        // The outermost edge along most of the side with the thing right behind it; or else the outermost at all.
        let top = |d: &usize| seen[*d].0 >= 0.6 && (d.saturating_sub(3)..=(d + 3).min(to + 1)).all(|e| seen[e].0 <= seen[*d].0);
        let edge = (3..to).filter(top).find(|d| seen[*d].1 > 0.35).or_else(|| (3..to).find(top));
        match edge {
            Some(d) => {
                // A wide top: its middle.
                let last = (d..(d + 4).min(to)).take_while(|e| seen[*e].0 >= seen[d].0 - 0.02).last().unwrap_or(d);
                Side { at: (d + last) / 2, share: seen[d].0, real: true }
            }
            None => Side { at: rough[k], share: 0.0, real: false },
        }
    });
    // Every side is an edge or the end of the glass, bar one that can't be made out if two others can.
    // A single edge has to be a good one.
    let vague = out.iter().filter(|s| !s.real && s.at > 0).count();
    let sure = out.iter().map(|s| s.share).fold(0.0, f32::max);
    let real = out.iter().filter(|s| s.real).count();
    (real > vague && vague <= 1 && (real > 1 || sure >= 0.8)).then(|| (out, out.iter().map(|s| s.share).sum::<f32>()))
}
