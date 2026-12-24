//! Finds the sheet of paper on the glass, so the empty glass around it can be
//! cut away and the sheet made straight.
//!
//! Two ways: paper that is darker or more coloured than the lid shows as a
//! solid shape; white paper under a white lid shows only as a faint shadow
//! along some of its sides. Either way, nothing but blank glass may end up
//! outside the box: with any doubt there is no box, and the page stays whole.
use crate::raster::{Gray, Raster};
use crate::split::{even_lid, flood, lid_level, settle, Frame, Piece, Pt, UNEVEN};
use image::{GrayImage, Luma, RgbImage};
use rayon::prelude::*;

/// A box on a scan, in pixels: its middle, its size, and how far it's tilted
/// (radians, clockwise as seen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub angle: f64,
}

impl PageBox {
    /// The spot `u` right of and `v` below the middle, along the box's own sides.
    pub fn at(&self, u: f64, v: f64) -> (f64, f64) {
        let (s, c) = self.angle.sin_cos();
        (self.x + c * u - s * v, self.y + s * u + c * v)
    }

    /// The reverse of `at`.
    pub fn within(&self, x: f64, y: f64) -> (f64, f64) {
        let (s, c) = self.angle.sin_cos();
        let (x, y) = (x - self.x, y - self.y);
        (c * x + s * y, c * y - s * x)
    }

    /// Top left, top right, bottom right, bottom left.
    pub fn corners(&self) -> [(f64, f64); 4] {
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        [self.at(-a, -b), self.at(a, -b), self.at(a, b), self.at(-a, b)]
    }

    fn frame(&self) -> Frame {
        let (a, b) = (self.w / 2.0, self.h / 2.0);
        Frame { mid: (self.x, self.y), angle: self.angle, reach: [a, b, a, b] }
    }
}

impl From<&Frame> for PageBox {
    fn from(f: &Frame) -> Self {
        let r = f.reach;
        let (x, y) = f.at((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0);
        PageBox { x, y, w: r[0] + r[2], h: r[1] + r[3], angle: f.angle }
    }
}

/// The box around the paper on a scan. `None` if the paper fills the glass or
/// its edges can't be told for sure.
pub fn find_page(scan: &RgbImage, dpi: Option<f32>) -> Option<PageBox> {
    let dpi = dpi.unwrap_or((scan.width().max(scan.height()) as f32 / 11.0).clamp(75.0, 1200.0)) as f64;
    let m = GrayImage::from_fn(scan.width(), scan.height(), |x, y| Luma([*scan.get_pixel(x, y).0.iter().min().unwrap()]));
    let (w, h) = (scan.width() as f64, scan.height() as f64);
    let worth = |b: PageBox| worth_it(b, w, h, dpi);
    search(&m, dpi, 4.5).and_then(worth).or_else(|| {
        // Perhaps the lid is gray in places. Then only something that stands out will do, with plenty of glass around it.
        let e = even_lid(&m, dpi)?;
        let some = |b: &PageBox| b.w * b.h < 0.8 * w * h;
        search(&e, dpi, 4.5).and_then(worth).filter(some).or_else(|| search(&e, dpi, UNEVEN as f64).and_then(worth).filter(some))
    })
}

/// Some side must lose at least 3 mm, or the sheet be visibly crooked.
fn worth_it(mut b: PageBox, w: f64, h: f64, dpi: f64) -> Option<PageBox> {
    if b.angle.abs() < 0.15f64.to_radians() {
        b.angle = 0.0;
    }
    let three = 3.0 / 25.4 * dpi;
    let c = b.corners();
    let lo = |i: fn(&Pt) -> f64| c.iter().map(i).fold(f64::MAX, f64::min);
    let hi = |i: fn(&Pt) -> f64| c.iter().map(i).fold(f64::MIN, f64::max);
    let trims = lo(|p| p.0).max(lo(|p| p.1)).max(w - hi(|p| p.0)).max(h - hi(|p| p.1)) > three;
    let sane = b.w.min(b.h) > 15.0 / 25.4 * dpi;
    (sane && (trims || b.angle.abs() > 0.5f64.to_radians())).then_some(b)
}

/// `slack`: how much darker than the lid counts as something.
fn search(m: &GrayImage, dpi: f64, slack: f64) -> Option<PageBox> {
    let f = (dpi / 100.0).max(1.0);
    let g = Gray::shrunk_gray(m, f as f32);
    if g.w < 60 || g.h < 60 {
        return None;
    }
    let mm = dpi / f / 25.4;
    let lid = lid_level(&g);
    let limit = lid - slack as f32;
    let up = |p: Pt| ((p.0 + 0.5) * f - 0.5, (p.1 + 0.5) * f - 0.5);
    let big = |b: PageBox| {
        let (x, y) = up((b.x, b.y));
        PageBox { x, y, w: b.w * f, h: b.h * f, angle: b.angle }
    };
    // JPEG leaves smudges up to a block (16 pixels) around anything. On a coarse scan that's several millimetres.
    let rim = (2.0 * mm).max(17.0 / f);
    // And they make a speck of dust look like more than it is.
    let coarse = dpi < 150.0;
    let blank = |b: &PageBox| blank_outside(&g, limit - 1.5, mm, b, f, rim, slack > 4.5, coarse);
    solid(&g, limit, mm)
        .map(|(fr, flush)| {
            // Onto the real edge at full size; sides at the end of the glass stay there.
            let b = big(PageBox::from(&fr));
            let mut s = settle(m, b.frame(), limit, dpi);
            for k in (0..4).filter(|&k| flush[k]) {
                s.reach[k] = s.reach[k].max(b.frame().reach[k]);
            }
            PageBox::from(&s)
        })
        .filter(blank)
        .or_else(|| faint(&g, lid, mm).map(big).filter(blank))
}

/// The scan inside the box, straightened. Whatever lies off the glass is white.
pub fn cut_page(scan: &RgbImage, b: &PageBox) -> RgbImage {
    let (sw, sh) = (scan.width() as f64, scan.height() as f64);
    if b.angle == 0.0 {
        let (x0, y0) = ((b.x - b.w / 2.0).round().clamp(0.0, sw - 1.0), (b.y - b.h / 2.0).round().clamp(0.0, sh - 1.0));
        let (x1, y1) = ((b.x + b.w / 2.0).round().clamp(x0 + 1.0, sw), (b.y + b.h / 2.0).round().clamp(y0 + 1.0, sh));
        return image::imageops::crop_imm(scan, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
    }
    let px = Raster::from_rgb(scan);
    let (w, h) = ((b.w.round() as usize).max(1), (b.h.round() as usize).max(1));
    let mut out = Raster { w, h, px: vec![[255.0; 3]; w * h] };
    out.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let p = b.at(x as f64 + 0.5 - b.w / 2.0, y as f64 + 0.5 - b.h / 2.0);
            let (px_x, px_y) = (p.0 - 0.5, p.1 - 0.5);
            if px_x > -1.0 && px_y > -1.0 && px_x < sw && px_y < sh {
                *o = px.sample(px_x as f32, px_y as f32);
            }
        }
    });
    out.to_rgb()
}

/// Paper that isn't lid-white: one solid shape, or several (then a level box
/// around them all). Also says which sides are at the end of the glass.
fn solid(g: &Gray, limit: f32, mm: f64) -> Option<(Frame, [bool; 4])> {
    let (w, h) = (g.w, g.h);
    // Anything thinner than about 2 mm (shadows, lines, the rim of the glass) doesn't count.
    let r = (0.9 * mm).round().max(1.0) as usize;
    let mut mask = Gray { w, h, px: g.px.iter().map(|&v| if v < limit { 1.0 } else { 0.0 }).collect() };
    fill_holes(&mut mask, (4.0 * mm * mm) as usize);
    let mut on: Vec<bool> = mask.box_blur(r).px.iter().map(|&v| v > 0.97).collect();
    let parts: Vec<Piece> = flood(&mut on, w).into_iter().map(|p| Piece::new(p, r)).filter(|p| p.narrow() as f64 > 15.0 * mm).collect();
    if parts.is_empty() || parts.iter().any(|p| p.fill < 0.93) {
        return None;
    }
    let mut fr = parts[0].frame.clone();
    if parts.len() > 1 {
        let c: Vec<Pt> = parts.iter().flat_map(|p| PageBox::from(&p.frame).corners()).collect();
        let e = c.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |e, p| [e[0].min(p.0), e[1].min(p.1), e[2].max(p.0), e[3].max(p.1)]);
        let (a, b) = ((e[2] - e[0]) / 2.0, (e[3] - e[1]) / 2.0);
        fr = Frame { mid: ((e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0), angle: 0.0, reach: [a, b, a, b] };
    }
    let c = PageBox::from(&fr).corners();
    let near = 1.5 * mm;
    let flush = [
        c[0].0.min(c[3].0) < near,
        c[0].1.min(c[1].1) < near,
        c[1].0.max(c[2].0) > w as f64 - 1.0 - near,
        c[2].1.max(c[3].1) > h as f64 - 1.0 - near,
    ];
    Some((fr, flush))
}

/// Set pixels enclosed by set pixels, up to `most` in a group (print in the
/// paper that happens to be white). Bigger ones could be blank glass.
fn fill_holes(m: &mut Gray, most: usize) {
    let mut off: Vec<bool> = m.px.iter().map(|&v| v == 0.0).collect();
    let mut stack = Vec::new();
    for s in 0..off.len() {
        if !off[s] {
            continue;
        }
        off[s] = false;
        stack.push(s);
        let mut all = vec![];
        while let Some(i) = stack.pop() {
            all.push(i);
            let (x, y) = (i % m.w, i / m.w);
            for n in [(x > 0).then(|| i - 1), (x + 1 < m.w).then(|| i + 1), (y > 0).then(|| i - m.w), (y + 1 < m.h).then(|| i + m.w)].into_iter().flatten() {
                if off[n] {
                    off[n] = false;
                    stack.push(n);
                }
            }
        }
        if all.len() <= most {
            all.into_iter().for_each(|i| m.px[i] = 1.0);
        }
    }
}

/// A long, straight, thin, faint line seen from one side of the glass inward.
struct Edge {
    /// Distance from that end of the glass, at `s` along the side (from its middle).
    d: f64,
    s: f64,
    slope: f64,
    hits: usize,
}

/// White paper: the outermost faint line along each side, where there is one.
fn faint(g: &Gray, lid: f32, mm: f64) -> Option<PageBox> {
    let (w, h) = (g.w as f64, g.h as f64);
    let mid = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
    let tilt = |k: usize, e: &Edge| if k == 2 || k == 1 { e.slope.atan() } else { -e.slope.atan() };
    // The middle of the part that shows.
    let spot = |k: usize, e: &Edge| [(e.d, h / 2.0 + e.s), (w / 2.0 + e.s, e.d), (w - 1.0 - e.d, h / 2.0 + e.s), (w / 2.0 + e.s, h - 1.0 - e.d)][k];
    let sides: Vec<Option<Edge>> = (0..4usize)
        .into_par_iter()
        .map(|k| {
            // Beyond a sheet's edge there's only glass. (The far edge, seen from this side, has the whole sheet beyond it.)
            outermost(g, k, lid, mm).filter(|e| {
                let (p, far) = (spot(k, e), 4.0 * (w + h));
                let mut fr = Frame { mid: p, angle: tilt(k, e), reach: [far; 4] };
                fr.reach[k] = 0.0;
                blank_outside(g, lid - 6.0, mm, &PageBox::from(&fr), 1.0, 2.0 * mm, false, false)
            })
        })
        .collect();
    // The clearest side sets the tilt; sides that disagree with it aren't this sheet's.
    let (bk, best) = sides.iter().enumerate().filter_map(|(k, e)| e.as_ref().map(|e| (k, e))).max_by_key(|(_, e)| e.hits)?;
    let a0 = tilt(bk, best);
    let ok = |k: usize, e: &Edge| (tilt(k, e) - a0).abs() < 0.7f64.to_radians();
    let (mut sum, mut n) = (0.0, 0.0);
    for (k, e) in sides.iter().enumerate() {
        if let Some(e) = e.as_ref().filter(|e| ok(k, e)) {
            sum += tilt(k, e) * e.hits as f64;
            n += e.hits as f64;
        }
    }
    let mut fr = Frame { mid, angle: sum / n, reach: [0.0; 4] };
    let all = PageBox { x: fr.mid.0, y: fr.mid.1, w: 0.0, h: 0.0, angle: fr.angle };
    let ends = [(0.0, 0.0), (w - 1.0, 0.0), (w - 1.0, h - 1.0), (0.0, h - 1.0)].map(|p| all.within(p.0, p.1));
    for k in 0..4 {
        let out = |p: &Pt| [-p.0, -p.1, p.0, p.1][k];
        fr.reach[k] = match sides[k].as_ref().filter(|e| ok(k, e)) {
            Some(e) => {
                let p = spot(k, e);
                out(&all.within(p.0, p.1))
            }
            None => ends.iter().map(out).fold(f64::MIN, f64::max),
        };
    }
    Some(PageBox::from(&fr))
}

fn outermost(g: &Gray, side: usize, lid: f32, mm: f64) -> Option<Edge> {
    let (along, deep) = if side % 2 == 0 { (g.h, g.w) } else { (g.w, g.h) };
    let get = |d: isize, s: isize| match side {
        0 => g.at(d, s),
        1 => g.at(s, d),
        2 => g.at(g.w as isize - 1 - d, s),
        _ => g.at(s, g.h as isize - 1 - d),
    };
    // Dark spots that are thin across: a shadow line, not a surface.
    let reach = (1.6 * mm).round() as isize;
    let first = (1.2 * mm).ceil() as isize;
    let last = deep as isize * 9 / 10;
    let mut spots = vec![];
    for s in 0..along as isize {
        for d in first..last {
            let v = get(d, s);
            if v < lid - 2.0 && get(d - reach, s).min(get(d + reach, s)) - v >= 1.5 {
                spots.push((d as f64, s as f64 - along as f64 / 2.0));
            }
        }
    }
    let least = (35.0 * mm) as usize;
    let mut good: Vec<Edge> = vec![];
    for step in -16..=16 {
        let slope = (step as f64 * 0.25).to_radians().tan();
        // How many different places along the side each line passes a dark spot.
        let mut n = vec![0u32; deep + 1];
        let mut seen = vec![i64::MIN; deep + 1];
        for &(d, s) in &spots {
            let b = (d - slope * s).round();
            for b in [b - 1.0, b, b + 1.0] {
                if b >= 0.0 && b <= deep as f64 && seen[b as usize] != s as i64 {
                    seen[b as usize] = s as i64;
                    n[b as usize] += 1;
                }
            }
        }
        good.extend((0..=deep).filter(|&b| n[b] as usize >= least).map(|b| Edge { d: b as f64, s: 0.0, slope, hits: n[b] as usize }));
    }
    let outer = good.iter().map(|e| e.d).fold(f64::MAX, f64::min);
    let mut e = good.into_iter().filter(|e| e.d <= outer + 3.0 * mm).max_by_key(|e| e.hits)?;
    // It must be one line, mostly unbroken, not dots that happen to line up.
    let mut near: Vec<Pt> = vec![];
    for _ in 0..4 {
        near = spots.iter().filter(|(d, s)| (d - e.slope * (s - e.s) - e.d).abs() <= 1.8).copied().collect();
        let k = near.len() as f64;
        let (md, ms) = near.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / k, m.1 + p.1 / k));
        let (sds, sss) = near.iter().fold((0.0, 0.0), |t, p| (t.0 + (p.0 - md) * (p.1 - ms), t.1 + (p.1 - ms).powi(2)));
        if sss > 0.0 {
            (e.slope, e.d, e.s) = (sds / sss, md, ms);
        }
    }
    let mut on: Vec<f64> = near.iter().map(|p| p.1).collect();
    on.sort_by(f64::total_cmp);
    on.dedup();
    let gap = 5.0 * mm;
    let (mut best, mut from) = (0usize, 0usize);
    for i in 1..=on.len() {
        if i == on.len() || on[i] - on[i - 1] > gap {
            let run = on[i - 1] - on[from];
            if (i - from) as f64 > 0.55 * run {
                best = best.max(i - from);
            }
            from = i;
        }
    }
    (best >= least).then_some(e)
}

/// Is there really nothing but blank glass, dust and shadow outside the box?
/// `rim`: how far around the box doesn't matter. `dirty`: the lid isn't the cleanest,
/// so lone dark specks are fine too. `coarse`: specks look bigger, and are fine too.
#[allow(clippy::too_many_arguments)]
fn blank_outside(g: &Gray, limit: f32, mm: f64, b: &PageBox, f: f64, rim: f64, dirty: bool, coarse: bool) -> bool {
    let b = PageBox { x: (b.x + 0.5) / f - 0.5, y: (b.y + 0.5) / f - 0.5, w: b.w / f, h: b.h / f, angle: b.angle };
    let end = 2.0 * mm;
    let mut on: Vec<bool> = (0..g.w * g.h)
        .map(|i| {
            let (x, y) = ((i % g.w) as f64, (i / g.w) as f64);
            let (u, v) = b.within(x, y);
            let outside = u.abs() > b.w / 2.0 + rim || v.abs() > b.h / 2.0 + rim;
            let edge = x < end || y < end || x > g.w as f64 - 1.0 - end || y > g.h as f64 - 1.0 - end;
            outside && !edge && g.px[i] < limit
        })
        .collect();
    // `flood` skips small groups, so measure here: writing is taller than dust, even if thin.
    let mut stack = vec![];
    let mut specks: Vec<Pt> = vec![];
    for s in 0..on.len() {
        if !on[s] {
            continue;
        }
        on[s] = false;
        stack.push(s);
        let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
        let mut darkest = f32::MAX;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % g.w, i / g.w);
            darkest = darkest.min(g.px[i]);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            for yy in y.saturating_sub(1)..=(y + 1).min(g.h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(g.w - 1) {
                    if on[yy * g.w + xx] {
                        on[yy * g.w + xx] = false;
                        stack.push(yy * g.w + xx);
                    }
                }
            }
        }
        // A speck or bit of lint is short and pale; writing is dark, or longer.
        let long = (x1 - x0 + 1).max(y1 - y0 + 1) as f64 / mm;
        if long > if coarse { 4.0 } else { 2.5 } {
            return false;
        }
        if long > 2.5 || (long > 1.2 && darkest < limit - 29.0) {
            if !dirty && !coarse {
                return false;
            }
            specks.push(((x0 + x1) as f64 / 2.0, (y0 + y1) as f64 / 2.0));
        }
    }
    // Letters come in company.
    let near = |a: &Pt, b: &Pt| (a.0 - b.0).hypot(a.1 - b.1) < 8.0 * mm;
    !specks.iter().enumerate().any(|(i, a)| specks[i + 1..].iter().any(|b| near(a, b)))
}
