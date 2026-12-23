//! Chops a glass full of photos into one straightened picture each.
use crate::raster::{Gray, Raster};
use image::{GrayImage, Luma, RgbImage};
use rayon::prelude::*;

#[derive(Clone, Debug)]
pub struct SplitOptions {
    /// Resolution of the scan. `None` guesses from a letter/A4-sized glass.
    pub dpi: Option<f32>,
    /// Millimetres to shave off every edge, so no sliver of lid shows.
    pub trim_mm: f32,
    /// Ignore anything with a side shorter than this many inches.
    pub smallest_in: f32,
}

impl Default for SplitOptions {
    fn default() -> Self {
        SplitOptions { dpi: None, trim_mm: 0.2, smallest_in: 0.7 }
    }
}

pub struct Photo {
    pub image: RgbImage,
    /// Where its middle was on the scan, in pixels. Pairs fronts with backs.
    pub center: (f32, f32),
    /// Degrees it was turned to straighten it.
    pub straightened: f32,
    pub dpi: f32,
    pub note: Option<String>,
}

pub(crate) type Pt = (f64, f64);

/// A tilted box: middle, tilt, and how far each side is from the middle
/// (left, top, right, bottom, seen with the tilt taken out).
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub mid: Pt,
    pub angle: f64,
    pub reach: [f64; 4],
}

impl Frame {
    pub fn at(&self, u: f64, v: f64) -> Pt {
        let (s, c) = self.angle.sin_cos();
        (self.mid.0 + c * u - s * v, self.mid.1 + s * u + c * v)
    }

    fn holds(&self, p: Pt) -> bool {
        let (s, c) = self.angle.sin_cos();
        let (x, y) = (p.0 - self.mid.0, p.1 - self.mid.1);
        let (u, v) = (c * x + s * y, c * y - s * x);
        let r = self.reach;
        u >= -r[0] && u <= r[2] && v >= -r[1] && v <= r[3]
    }
}

/// Photos in reading order: top row first, left to right.
pub fn split_photos(scan: &RgbImage, opt: &SplitOptions) -> Vec<Photo> {
    let dpi = opt.dpi.unwrap_or((scan.width().max(scan.height()) as f32 / 11.0).clamp(75.0, 1200.0));
    // The darkest colour channel: the lid is white in all three, tints aren't.
    let m = GrayImage::from_fn(scan.width(), scan.height(), |x, y| Luma([*scan.get_pixel(x, y).0.iter().min().unwrap()]));
    // A lid that's gray in places is blotchy too: ask for more of a difference there.
    let (m, slack) = match even_lid(&m, dpi as f64) {
        Some(e) => (e, UNEVEN),
        None => (m, 4.5),
    };
    let f = (dpi / 100.0).max(1.0);
    let small = Gray::shrunk_gray(&m, f);
    let lid = lid_level(&small);
    let limit = lid - slack;
    let blobs = blobs(&small, limit, opt.smallest_in * dpi / f);
    let px = Raster::from_rgb(scan);
    let mut out: Vec<Photo> = blobs
        .into_par_iter()
        .filter_map(|(mut fr, filled)| {
            fr.mid = ((fr.mid.0 + 0.5) * f as f64 - 0.5, (fr.mid.1 + 0.5) * f as f64 - 0.5);
            fr.reach = fr.reach.map(|r| r * f as f64);
            let fr = settle(&m, fr, limit, dpi as f64);
            cut(&px, &fr, opt, dpi).map(|(image, center)| Photo {
                image,
                center,
                straightened: -fr.angle.to_degrees() as f32,
                dpi,
                note: (filled < 0.88).then(|| "isn't a clean rectangle; two photos may be touching".into()),
            })
        })
        .collect();
    out.sort_by(|a, b| a.center.1.total_cmp(&b.center.1));
    // Photos whose middles are at about the same height form a row.
    let mut row = 0;
    for i in 1..=out.len() {
        let same = |a: &Photo, b: &Photo| (b.center.1 - a.center.1) < 0.35 * a.image.height().min(b.image.height()) as f32;
        if i == out.len() || !same(&out[row], &out[i]) {
            out[row..i].sort_by(|a, b| a.center.0.total_cmp(&b.center.0));
            row = i;
        }
    }
    out
}

/// The lid is the most common light level.
pub(crate) fn lid_level(g: &Gray) -> f32 {
    let mut n = [0u32; 256];
    g.px.iter().for_each(|v| n[v.round() as usize] += 1);
    let near = |i: usize| (i.saturating_sub(1)..=(i + 1).min(255)).map(|j| n[j]).sum::<u32>();
    (200..256).max_by_key(|&i| (near(i), i)).unwrap_or(255) as f32
}

/// How much darker than an uneven lid something has to be.
pub(crate) const UNEVEN: f32 = 14.0;

/// Some lids look gray toward the ends of the glass, where less light falls (up
/// to about 25 mm in on an Epson V300). That gray is part of the lid: lift it to
/// the level of the rest. Only what fades in gradually, along (nearly) the
/// whole of a side, counts; an edge of paper is a step. `None` if the lid is even.
pub(crate) fn even_lid(m: &GrayImage, dpi: f64) -> Option<GrayImage> {
    let f = (dpi / 100.0).max(1.0);
    let g = Gray::shrunk_gray(m, f as f32);
    let lid = lid_level(&g);
    let mm = dpi / f / 25.4;
    let deep = (25.0 * mm) as usize;
    if g.w < 3 * deep || g.h < 3 * deep {
        return None;
    }
    let (w, h) = (m.width() as usize, m.height() as usize);
    // How much to lift each column and each row by.
    let (mut across, mut down) = (vec![1f32; w], vec![1f32; h]);
    for side in 0..4 {
        let (along, get): (usize, Box<dyn Fn(usize, usize) -> f32>) = match side {
            0 => (g.h, Box::new(|d, s| g.px[s * g.w + d])),
            1 => (g.w, Box::new(|d, s| g.px[d * g.w + s])),
            2 => (g.h, Box::new(|d, s| g.px[s * g.w + g.w - 1 - d])),
            _ => (g.w, Box::new(|d, s| g.px[(g.h - 1 - d) * g.w + s])),
        };
        // The lid is the lightest thing there, bar a little noise. Look further up if photos cover most of the side.
        let half = (0.5 * mm).round().max(1.0) as usize;
        let rim = (1.5 * mm).ceil() as usize;
        let shade = [80, 92].into_iter().find_map(|part| {
            let mut shade: Vec<f32> = (0..deep)
                .map(|d| {
                    let mut v: Vec<f32> = (0..along).map(|s| get(d, s)).collect();
                    *v.select_nth_unstable_by(along * part / 100, f32::total_cmp).1
                })
                .collect();
            // From the inside out it can only get darker.
            for d in (0..deep - 1).rev() {
                shade[d] = shade[d].min(shade[d + 1]);
            }
            let gradual = (rim..deep - half).all(|d| shade[d + half] - shade[d] <= 3.0);
            (shade[deep - 1] >= lid - 3.0 && shade[rim] <= lid - 2.0 && shade[rim] >= lid - 60.0 && gradual).then_some(shade)
        });
        let Some(shade) = shade else { continue };
        let lift = if side % 2 == 0 { &mut across } else { &mut down };
        let n = lift.len();
        for i in 0..n.min((deep as f64 * f) as usize) {
            let at = (((i as f64 + 0.5) / f - 0.5).max(0.0)).min(deep as f64 - 1.001);
            let (a, t) = (at as usize, at.fract() as f32);
            let v = shade[a] * (1.0 - t) + shade[a + 1] * t;
            let k = if side < 2 { i } else { n - 1 - i };
            lift[k] = lift[k].max(lid / v.max(1.0));
        }
    }
    across.iter().chain(&down).any(|&v| v > 1.0).then(|| GrayImage::from_fn(w as u32, h as u32, |x, y| Luma([(m.get_pixel(x, y)[0] as f32 * across[x as usize] * down[y as usize]).round().min(255.0) as u8])))
}

/// Rough boxes around whatever isn't lid, one per photo, and how full each is.
fn blobs(g: &Gray, limit: f32, smallest: f32) -> Vec<(Frame, f64)> {
    let (w, h) = (g.w, g.h);
    let ink = Gray { w, h, px: g.px.iter().map(|&v| if v < limit { 1.0 } else { 0.0 }).collect() };
    // Majority vote drops dust and hairs. Outer columns repeat, so prints flush with the glass survive.
    let mut on: Vec<bool> = ink.box_blur(1).px.iter().map(|&v| v > 0.5).collect();
    // Pry close neighbours apart first, while each group is only what really touches.
    let mut found: Vec<Piece> = flood(&mut on, w).into_iter().flat_map(|p| pry_apart(p, w, h, smallest)).collect();
    // White patches can break one photo into pieces, which lie inside its (tilted) box.
    'again: loop {
        for i in 0..found.len() {
            for j in 0..found.len() {
                let (a, b) = (&found[i], &found[j]);
                let inside = || b.pts.iter().filter(|p| a.frame.holds(**p)).count();
                if i != j && a.fill > 0.88 && b.pts.len() <= a.pts.len() && inside() * 10 > b.pts.len() * 4 {
                    let mut pts = found[i].pts.clone();
                    pts.extend(&found[j].pts);
                    let grow = found[i].grow.max(found[j].grow);
                    found[i] = Piece::new(pts, grow);
                    found.swap_remove(j);
                    continue 'again;
                }
            }
        }
        break;
    }
    found.into_iter().filter(|p| p.narrow() >= smallest).map(|p| (p.frame, p.fill)).collect()
}

pub(crate) struct Piece {
    pub pts: Vec<Pt>,
    /// How much was shaved off to separate it from a neighbour.
    grow: usize,
    pub frame: Frame,
    /// Share of the box that is filled; near 1 for a real print.
    pub fill: f64,
}

impl Piece {
    pub fn new(pts: Vec<Pt>, grow: usize) -> Piece {
        let hull = hull(&pts);
        let mut frame = tightest_box(&hull);
        let r = frame.reach;
        let fill = area(&hull) / ((r[0] + r[2]) * (r[1] + r[3])).max(1.0);
        frame.reach = r.map(|v| v + grow as f64);
        Piece { pts, grow, frame, fill }
    }

    pub fn narrow(&self) -> f32 {
        let r = self.frame.reach;
        (r[0] + r[2]).min(r[1] + r[3]) as f32
    }
}

/// Connected groups of set pixels. Clears the mask.
pub(crate) fn flood(on: &mut [bool], w: usize) -> Vec<Vec<Pt>> {
    let h = on.len() / w;
    let mut found = Vec::new();
    let mut stack = Vec::new();
    for s in 0..on.len() {
        if !on[s] {
            continue;
        }
        on[s] = false;
        stack.push(s);
        let mut pts = Vec::new();
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            pts.push((x as f64, y as f64));
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    if on[yy * w + xx] {
                        on[yy * w + xx] = false;
                        stack.push(yy * w + xx);
                    }
                }
            }
        }
        if pts.len() > 40 {
            found.push(pts);
        }
    }
    found
}

/// One group as it is, or several if it's really close neighbours whose shadows run together.
fn pry_apart(pts: Vec<Pt>, w: usize, h: usize, smallest: f32) -> Vec<Piece> {
    let mut mask = Gray { w, h, px: vec![0.0; w * h] };
    pts.iter().for_each(|p| mask.px[p.1 as usize * w + p.0 as usize] = 1.0);
    let whole = Piece::new(pts, 0);
    if whole.fill > 0.93 || whole.narrow() < smallest {
        return vec![whole];
    }
    // White patches inside a photo count as photo: fill whatever the outside can't reach.
    let mut outside: Vec<usize> = (0..w * h).filter(|i| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1).filter(|&i| mask.px[i] == 0.0).collect();
    let mut open = vec![false; w * h];
    outside.iter().for_each(|&i| open[i] = true);
    while let Some(i) = outside.pop() {
        let (x, y) = (i % w, i / w);
        for n in [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten() {
            if !open[n] && mask.px[n] == 0.0 {
                open[n] = true;
                outside.push(n);
            }
        }
    }
    (0..w * h).filter(|&i| !open[i]).for_each(|i| mask.px[i] = 1.0);
    for r in 1..=4 {
        let mut on: Vec<bool> = mask.box_blur(r).px.iter().map(|&v| v > 0.999).collect();
        let mut parts: Vec<Piece> = flood(&mut on, w).into_iter().map(|p| Piece::new(p, r)).collect();
        parts.retain(|p| p.narrow() >= smallest);
        if parts.len() > 1 && parts.iter().all(|p| p.fill > 0.9) {
            return parts;
        }
    }
    vec![whole]
}

fn hull(pts: &[Pt]) -> Vec<Pt> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let half = |it: &mut dyn Iterator<Item = &Pt>| {
        let mut h: Vec<Pt> = Vec::new();
        for &c in it {
            while h.len() > 1 {
                let (a, b) = (h[h.len() - 2], h[h.len() - 1]);
                if (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0) > 0.0 {
                    break;
                }
                h.pop();
            }
            h.push(c);
        }
        h.pop();
        h
    };
    let mut h = half(&mut p.iter());
    h.extend(half(&mut p.iter().rev()));
    h
}

fn area(h: &[Pt]) -> f64 {
    (0..h.len()).map(|i| (h[i], h[(i + 1) % h.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f64>().abs() / 2.0
}

fn tightest_box(h: &[Pt]) -> Frame {
    let mut best = (f64::MAX, 0.0, [0.0; 4]);
    for i in 0..h.len() {
        let (a, b) = (h[i], h[(i + 1) % h.len()]);
        let q = std::f64::consts::FRAC_PI_2;
        let t = (b.1 - a.1).atan2(b.0 - a.0);
        let t = t - (t / q).round() * q;
        let (s, c) = t.sin_cos();
        let e = h.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |e, p| {
            let (u, v) = (c * p.0 + s * p.1, c * p.1 - s * p.0);
            [e[0].min(u), e[1].min(v), e[2].max(u), e[3].max(v)]
        });
        let size = (e[2] - e[0]) * (e[3] - e[1]);
        if size < best.0 {
            best = (size, t, e);
        }
    }
    let (_, angle, e) = best;
    let (s, c) = angle.sin_cos();
    let (u, v) = ((e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0);
    let (a, b) = ((e[2] - e[0]) / 2.0, (e[3] - e[1]) / 2.0);
    Frame { mid: (c * u - s * v, s * u + c * v), angle, reach: [a, b, a, b] }
}

/// Moves each side of the box onto the print's real edge. The rough box also
/// holds the soft shadow a print casts on the lid.
pub(crate) fn settle(m: &GrayImage, mut fr: Frame, limit: f32, dpi: f64) -> Frame {
    let (w, h) = (m.width() as f64, m.height() as f64);
    let get = |p: Pt| {
        let (x, y) = (p.0.round(), p.1.round());
        (x >= 0.0 && y >= 0.0 && x < w && y < h).then(|| m.get_pixel(x as u32, y as u32)[0] as f32)
    };
    for _ in 0..2 {
        // Slope and position of each side: distance out = a + b * (place along the side).
        let mut sides = [None; 4];
        for (k, side) in sides.iter_mut().enumerate() {
            let (lo, hi) = if k % 2 == 0 { (-fr.reach[1], fr.reach[3]) } else { (-fr.reach[0], fr.reach[2]) };
            let out = |d: f64, t: f64| match k {
                0 => fr.at(-d, t),
                1 => fr.at(t, -d),
                2 => fr.at(d, t),
                _ => fr.at(t, d),
            };
            let (start, stop) = (fr.reach[k] + 0.04 * dpi, fr.reach[k] - 0.13 * dpi);
            let mut real = Vec::new();
            let mut soft = Vec::new();
            let mut offglass = 0;
            const N: usize = 160;
            for i in 0..N {
                let t = lo + (hi - lo) * (0.04 + 0.92 * i as f64 / (N - 1) as f64);
                if get(out(fr.reach[k] + 0.02 * dpi, t)).is_none() {
                    offglass += 1;
                    continue;
                }
                let mut d = start;
                let mut outer = f64::NAN;
                let mut dip = f32::MAX;
                while d > stop {
                    if let Some(v) = get(out(d, t)) {
                        if outer.is_nan() && v < limit - 2.0 {
                            outer = d;
                            soft.push((t, d));
                        }
                        if !outer.is_nan() {
                            // Shadows are narrow and stay light: anything dark near the
                            // outside is the print, and so is paper lighter than the shadow.
                            if outer - d > 0.05 * dpi {
                                break;
                            }
                            dip = dip.min(v);
                            if v < 150.0 || v > dip + 14.0 {
                                real.push((t, d));
                                break;
                            }
                        }
                    }
                    d -= 0.5;
                }
            }
            if offglass > N / 3 {
                continue; // runs to the end of the glass: nothing to see there
            }
            // Sides facing the lamp may cast no shadow; there the outside is the edge.
            *side = line(&real, dpi).filter(|l| l.2 >= N / 5).or_else(|| line(&soft, dpi));
        }
        // All four sides share one tilt; longer agreement counts for more.
        let (mut sum, mut n) = (0.0, 0.0);
        for (k, s) in sides.iter().enumerate() {
            if let Some((_, b, c)) = s {
                let turn = if k == 0 || k == 3 { *b } else { -*b };
                sum += turn.atan() * *c as f64;
                n += *c as f64;
            }
        }
        for (k, s) in sides.iter().enumerate() {
            if let Some((a, _, _)) = s {
                fr.reach[k] = *a;
            }
        }
        if n > 0.0 {
            fr.angle += sum / n;
        }
    }
    // Sides at the end of the glass: pull in until the tilted box fits.
    for k in 0..4 {
        let fits = |fr: &Frame| {
            let r = fr.reach;
            let c = [fr.at(-r[0], -r[1]), fr.at(r[2], -r[1]), fr.at(r[2], r[3]), fr.at(-r[0], r[3])];
            let (a, b) = [(c[0], c[3]), (c[0], c[1]), (c[1], c[2]), (c[3], c[2])][k];
            let side = [a.0.min(b.0), a.1.min(b.1), w - 1.0 - a.0.max(b.0), h - 1.0 - a.1.max(b.1)][k];
            side >= -0.5
        };
        while !fits(&fr) && fr.reach[k] > 1.0 {
            fr.reach[k] -= 0.5;
        }
    }
    fr
}

/// Line through most of the points: (distance at t = 0, slope, how many agree).
fn line(p: &[Pt], dpi: f64) -> Option<(f64, f64, usize)> {
    if p.len() < 12 {
        return None;
    }
    let tol = (dpi / 150.0).max(1.0);
    let (mut best, mut n) = ((0.0, 0.0), 0);
    for i in 0..p.len() {
        for j in (i + p.len() / 4..p.len()).step_by(3) {
            let b = (p[j].1 - p[i].1) / (p[j].0 - p[i].0);
            if !b.is_finite() || b.abs() > 0.1 {
                continue;
            }
            let a = p[i].1 - b * p[i].0;
            let c = p.iter().filter(|q| (a + b * q.0 - q.1).abs() < tol).count();
            if c > n {
                (best, n) = ((a, b), c);
            }
        }
    }
    let ok: Vec<&Pt> = p.iter().filter(|q| (best.0 + best.1 * q.0 - q.1).abs() < tol).collect();
    if ok.len() < 12 {
        return None;
    }
    let k = ok.len() as f64;
    let (mt, md) = ok.iter().fold((0.0, 0.0), |m, q| (m.0 + q.0 / k, m.1 + q.1 / k));
    let (sxy, sxx) = ok.iter().fold((0.0, 0.0), |s, q| (s.0 + (q.0 - mt) * (q.1 - md), s.1 + (q.0 - mt).powi(2)));
    let b = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    Some((md - b * mt, b, ok.len()))
}

fn cut(px: &Raster, fr: &Frame, opt: &SplitOptions, dpi: f32) -> Option<(RgbImage, (f32, f32))> {
    let trim = (opt.trim_mm / 25.4 * dpi) as f64;
    let r = fr.reach.map(|r| r - trim);
    let (w, h) = ((r[0] + r[2]).floor(), (r[1] + r[3]).floor());
    if w.min(h) < (opt.smallest_in * dpi) as f64 {
        return None;
    }
    let (wu, hu) = (w as usize, h as usize);
    let mut out = Raster { w: wu, h: hu, px: vec![[0.0; 3]; wu * hu] };
    out.px.par_chunks_mut(wu).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let p = fr.at(x as f64 - r[0] + 0.5, y as f64 - r[1] + 0.5);
            *o = px.sample(p.0 as f32, p.1 as f32);
        }
    });
    let c = fr.at((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0);
    Some((out.to_rgb(), (c.0 as f32, c.1 as f32)))
}
