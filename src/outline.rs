//! Where a scan is, found from where it isn't: from each side of the glass
//! inward, row by row, to the first thing that isn't lid. Where those spots
//! make up a straight line, broken or not, there's an edge. A speck of dust
//! touches a few rows and never makes a line, so it has no say.
//!
//! The four sides are chosen together: each must be such a line, or the thing
//! must run to the end of the glass there; a line must stop where its
//! neighbours are; and what's left outside must be plain. Black, gray or white
//! behind makes no difference. An aid: a good guess, not a certain answer.

use image::{imageops, RgbImage};
use rayon::prelude::*;

use crate::page::{find_page, PageBox};

type Rgb = [f32; 3];

fn apart(a: Rgb, b: Rgb) -> f32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f32::max)
}

struct Small {
    w: usize,
    h: usize,
    /// Pixels to a millimetre.
    mm: f64,
    px: Vec<Rgb>,
}

impl Small {
    /// How far a side is from the opposite one, and how long it is.
    fn deep(&self, k: usize) -> (usize, usize) {
        if k % 2 == 0 { (self.w, self.h) } else { (self.h, self.w) }
    }

    /// The pixel `d` in from side `k` (left, top, right, bottom), `t` along it.
    fn spot(&self, k: usize, d: f64, t: f64) -> (f64, f64) {
        match k {
            0 => (d, t),
            1 => (t, d),
            2 => (self.w as f64 - 1.0 - d, t),
            _ => (t, self.h as f64 - 1.0 - d),
        }
    }

    fn at(&self, k: usize, d: usize, t: usize) -> Rgb {
        let (x, y) = self.spot(k, d as f64, t as f64);
        self.px[y as usize * self.w + x as usize]
    }
}

/// The direction in which a side's slope tilts the box.
const SIGN: [f64; 4] = [-1.0, 1.0, 1.0, -1.0];

/// A straight run of steps seen from one side.
#[derive(Clone, Debug)]
struct Line {
    tilt: f64,
    /// Where on the scan the steps are that make it up, half a millimetre of it each.
    spots: Vec<(f64, f64)>,
    /// Where it's broken but goes on a little further in: pages of a book, or its cover behind them.
    inner: Vec<(f64, f64)>,
    /// It's the same on both sides: a shadow or a fold, or print on paper that looks like the lid.
    alike: bool,
}

#[derive(Clone, Copy)]
enum Side<'a> {
    Line(&'a Line),
    /// The thing runs to the end of the glass.
    End,
    /// Nothing to see: where the neighbours stop.
    Unseen,
}

/// The best guess at the edges, for a window where the box can be dragged
/// right: lines first, then `find_page`.
pub fn find_edges(scan: &RgbImage, dpi: Option<f32>) -> Option<PageBox> {
    let (lines, page) = rayon::join(|| find_outline(scan, dpi), || find_page(scan, dpi));
    let (Some(l), Some(p)) = (lines, page) else { return lines.or(page) };
    let mm = dpi.map_or(scan.width().max(scan.height()) as f64 / 280.0, |d| d as f64 / 25.4);
    // Where they agree, `find_page` has looked at every pixel. On a coarse scan it takes smudges in.
    if l.corners().iter().zip(p.corners()).all(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) < 4.0 * mm) {
        return Some(if mm > 5.9 { p } else { l });
    }
    // White paper under a white lid is what it's made for. There a line may be print, with more of it outside.
    let mut out: Vec<u8> = (0..scan.height())
        .step_by((2.0 * mm).max(1.0) as usize)
        .flat_map(|y| (0..scan.width()).step_by((2.0 * mm).max(1.0) as usize).map(move |x| (x, y)))
        .filter(|(x, y)| {
            let (u, v) = l.within(*x as f64, *y as f64);
            u.abs() > l.w / 2.0 + 2.0 * mm || v.abs() > l.h / 2.0 + 2.0 * mm
        })
        .map(|(x, y)| *scan.get_pixel(x, y).0.iter().min().unwrap())
        .collect();
    let mid = out.len() / 2;
    let white = !out.is_empty() && *out.select_nth_unstable(mid).1 > 243;
    let within = l.corners().iter().all(|c| {
        let (u, v) = p.within(c.0, c.1);
        u.abs() < p.w / 2.0 + 3.0 * mm && v.abs() < p.h / 2.0 + 3.0 * mm
    });
    Some(if white && within { p } else { l })
}

/// The box around whatever is on the glass, whatever is behind it. `None` if
/// nothing stands out or it fills the glass.
pub fn find_outline(scan: &RgbImage, dpi: Option<f32>) -> Option<PageBox> {
    let dpi = dpi.unwrap_or((scan.width().max(scan.height()) as f32 / 11.0).clamp(75.0, 1200.0)) as f64;
    // A quarter of a millimetre to a pixel.
    let f = (dpi / 101.6).max(1.0);
    let (w, h) = ((scan.width() as f64 / f) as usize, (scan.height() as f64 / f) as usize);
    let mm = dpi / f / 25.4;
    if (w.min(h) as f64) < 40.0 * mm {
        return None;
    }
    let t = imageops::blur(&imageops::thumbnail(scan, w as u32, h as u32), 0.7);
    let s = Small { w, h, mm, px: t.pixels().map(|p| p.0.map(f32::from)).collect() };
    let lines: Vec<Vec<Line>> = (0..4usize).into_par_iter().map(|k| lines(&s, k)).collect();
    let sides: Vec<Vec<Side>> = lines.iter().map(|l| l.iter().map(Side::Line).chain([Side::End, Side::Unseen]).collect()).collect();
    let field = Field::new(&s);
    let mut tries = vec![];
    for a in &sides[0] {
        for b in &sides[1] {
            for c in &sides[2] {
                for d in &sides[3] {
                    let q = [*a, *b, *c, *d];
                    let seen = q.iter().filter(|s| matches!(s, Side::Line(_))).count();
                    let unseen = q.iter().filter(|s| matches!(s, Side::Unseen)).count();
                    if seen > 0 && unseen <= 1 && (unseen == 0 || seen > 1) {
                        tries.push(q);
                    }
                }
            }
        }
    }
    let (b, _) = tries.into_par_iter().filter_map(|q| judge(&s, &field, &q)).max_by(|a, b| a.1.total_cmp(&b.1))?;
    // Worth it? At least 3 mm off somewhere, or visibly crooked.
    let c = b.corners();
    let ends = [
        c[0].0.max(c[3].0),
        c[0].1.max(c[1].1),
        w as f64 - 1.0 - c[1].0.min(c[2].0),
        h as f64 - 1.0 - c[2].1.min(c[3].1),
    ];
    if ends.iter().all(|e| *e < 3.0 * mm) && b.angle.abs() < 0.5f64.to_radians() {
        return None;
    }
    let k = (scan.width() as f64 / w as f64, scan.height() as f64 / h as f64);
    let angle = if b.angle.abs() < 0.1f64.to_radians() { 0.0 } else { b.angle };
    Some(PageBox { x: (b.x + 0.5) * k.0, y: (b.y + 0.5) * k.1, w: b.w * k.0, h: b.h * k.1, angle })
}

/// Steps met on the way in from side `k`: how far in, where along the side, and
/// whether they last, or it's soon lid again (a letter, a shadow).
fn steps(s: &Small, k: usize) -> Vec<(f64, f64, bool)> {
    let (deep, along) = s.deep(k);
    let mm = s.mm;
    let px = |v: f64| ((v * mm).round() as usize).max(1);
    let (near, look, rim) = (px(0.7), px(3.0), px(0.6));
    (0..along)
        .into_par_iter()
        .flat_map_iter(|t| {
            // A little of the rows beside it, against noise.
            let (a, b) = (t.saturating_sub(1), (t + 1).min(along - 1));
            let v: Vec<Rgb> = (0..deep)
                .map(|d| {
                    let (p, q, r) = (s.at(k, d, a), s.at(k, d, t), s.at(k, d, b));
                    std::array::from_fn(|c| (p[c] + q[c] + r[c]) / 3.0)
                })
                .collect();
            let mut found = vec![];
            let mut lid = v[rim];
            let mut d = rim + near;
            while d + 2 < deep * 19 / 20 && found.len() < 3 {
                let light = lid.iter().copied().fold(0.0, f32::max);
                // In the dark a smaller difference counts.
                let least = 5.0 + light * 0.012;
                if apart(v[d], lid) < least {
                    // Lids change slowly from place to place.
                    let old = v[d - near];
                    let share = 1.0 / (2.5 * mm as f32);
                    (0..3).for_each(|c| lid[c] += (old[c] - lid[c]) * share);
                    d += 1;
                    continue;
                }
                // Smudges come first; the edge is where most of the change is.
                let end = (d + look).min(deep - 1);
                let far: Vec<f32> = (d - 1..=end).map(|e| apart(v[e], lid)).collect();
                let most = far.iter().copied().fold(0.0, f32::max);
                let i = far.iter().position(|v| *v >= most * 0.5).unwrap_or(0);
                let part = if i > 0 && far[i] > far[i - 1] { ((far[i] - most * 0.5) / (far[i] - far[i - 1])).clamp(0.0, 1.0) } else { 0.0 };
                let edge = d - 1 + i;
                let past = edge + px(1.5)..(edge + px(3.5)).min(deep);
                let still = past.clone().filter(|e| apart(v[*e], lid) > least * 0.8).count() * 2 > past.len();
                found.push((edge as f64 - part as f64, t as f64, still));
                // Go on from where it settles, whether that's lid again or not.
                d = (edge + px(1.0)).min(deep - 1);
                while d + near < deep && apart(v[d], v[d + near]) > least {
                    d += 1;
                }
                lid = v[d.min(deep - 1)];
                d += near;
            }
            found
        })
        .collect()
}

/// The straight lines the steps make, broken ones too.
fn lines(s: &Small, k: usize) -> Vec<Line> {
    let mm = s.mm;
    let (deep, along) = s.deep(k);
    let mut left = steps(s, k);
    let all = left.clone();
    let half = along as f64 / 2.0;
    let bin = 0.35 * mm;
    let bins = (deep as f64 / bin) as usize + 2;
    let mut out = vec![];
    while out.len() < 5 {
        // The most steps on one line.
        let best = (-50..=50i32)
            .into_par_iter()
            .filter_map(|a| {
                let b = (a as f64 * 0.1).to_radians().tan();
                let mut n = vec![0u32; bins];
                for (d, t, _) in &left {
                    let at = ((d - b * (t - half)) / bin).round();
                    if at >= 0.0 && (at as usize) < bins {
                        n[at as usize] += 1;
                    }
                }
                (0..bins - 1).map(|i| (n[i] + n[i + 1], i)).max().map(|(n, i)| (n, -a.abs(), b, (i as f64 + 0.5) * bin))
            })
            .max_by(|x, y| (x.0, x.1).cmp(&(y.0, y.1)));
        let Some((n, _, mut b, mut a)) = best else { break };
        if (n as f64) < 15.0 * mm {
            break;
        }
        let mut on: Vec<(f64, f64, bool)> = vec![];
        for reach in [0.7, 0.5, 0.35, 0.35] {
            on = left.iter().filter(|(d, t, _)| (d - a - b * (t - half)).abs() <= reach * mm).copied().collect();
            let n = on.len() as f64;
            if n < 8.0 {
                break;
            }
            let (md, mt) = on.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + (p.1 - half) / n));
            let (x, y) = on.iter().fold((0.0, 0.0), |m, p| (m.0 + (p.1 - half - mt) * (p.0 - md), m.1 + (p.1 - half - mt).powi(2)));
            if y > 0.0 {
                b = x / y;
            }
            a = md - b * mt;
        }
        left.retain(|(d, t, _)| (d - a - b * (t - half)).abs() > 0.8 * mm);
        on.sort_by(|p, q| p.1.total_cmp(&q.1));
        // At least 4 mm at a time, or it's the margin of some text, or dust. A thin
        // line, with lid behind it again, must be next to unbroken: text isn't.
        let thin = on.iter().filter(|p| p.2).count() * 2 < on.len();
        let gap = if thin { 0.6 } else { 1.2 } * mm;
        let mut kept: Vec<f64> = vec![];
        let mut from = 0;
        for i in 1..=on.len() {
            if i == on.len() || on[i].1 - on[i - 1].1 > gap {
                if on[i - 1].1 - on[from].1 >= if thin { 12.0 } else { 4.0 } * mm {
                    kept.extend(on[from..i].iter().map(|p| p.1));
                }
                from = i;
            }
        }
        kept.dedup();
        if (kept.len() as f64) < 12.0 * mm {
            continue;
        }
        let mut half_mm = vec![0u8; along * 2];
        let cell = |t: f64| (t / (0.5 * mm)) as usize;
        kept.iter().for_each(|t| half_mm[cell(*t)] = 2);
        for (d, t, lasts) in &all {
            let over = d - a - b * (t - half);
            if *lasts && over > 0.0 && over < 5.0 * mm && half_mm[cell(*t)] == 0 {
                half_mm[cell(*t)] = 1;
            }
        }
        let part = |which: u8| -> Vec<(f64, f64)> {
            let at = |c: usize| (c as f64 + 0.5) * 0.5 * mm;
            half_mm.iter().enumerate().filter(|(_, v)| **v == which).map(|(c, _)| s.spot(k, a + b * (at(c) - half), at(c))).collect()
        };
        let (first, last) = (kept[0], kept[kept.len() - 1]);
        let strip = |from: f64| -> Rgb {
            let mut v: [Vec<f32>; 3] = Default::default();
            let mut t = first;
            while t <= last {
                for e in 0..4 {
                    let d = a + b * (t - half) + (from + 0.5 * e as f64) * mm;
                    let c = s.at(k, (d.round().max(0.0) as usize).min(deep - 1), t as usize);
                    (0..3).for_each(|i| v[i].push(c[i]));
                }
                t += 0.5 * mm;
            }
            v.map(|mut v| {
                let m = v.len() / 2;
                *v.select_nth_unstable_by(m, f32::total_cmp).1
            })
        };
        let alike = apart(strip(-3.0), strip(2.0)) < 9.0;
        out.push(Line { tilt: SIGN[k] * b.atan(), spots: part(2), inner: part(1), alike });
    }
    out
}

/// The scan on a coarse grid: the color, and whether it's plain there.
struct Field {
    /// Where, what color, plain?
    at: Vec<((f64, f64), Rgb, bool)>,
    /// The same just inside each end of the glass.
    ends: [Vec<((f64, f64), Rgb, bool)>; 4],
}

impl Field {
    fn new(s: &Small) -> Field {
        let r = (0.8 * s.mm).round().max(1.0) as isize;
        let one = |x: f64, y: f64| {
            let get = |dx: isize, dy: isize| {
                let (u, v) = ((x as isize + dx).clamp(0, s.w as isize - 1), (y as isize + dy).clamp(0, s.h as isize - 1));
                s.px[v as usize * s.w + u as usize]
            };
            let all = [get(0, 0), get(-r, 0), get(r, 0), get(0, -r), get(0, r)];
            let plain = all[1..].iter().all(|p| apart(*p, all[0]) < 11.0);
            ((x, y), std::array::from_fn(|c| all.iter().map(|p| p[c]).sum::<f32>() / 5.0), plain)
        };
        let grid = 1.5 * s.mm;
        let rim = 1.5 * s.mm;
        let (nx, ny) = (((s.w as f64 - 2.0 * rim) / grid) as usize, ((s.h as f64 - 2.0 * rim) / grid) as usize);
        let at = (0..=ny).flat_map(|j| (0..=nx).map(move |i| (i, j))).map(|(i, j)| one(rim + i as f64 * grid, rim + j as f64 * grid)).collect();
        let ends = std::array::from_fn(|k| {
            let long = s.deep(k).1 as f64;
            (0..(long / s.mm) as usize)
                .map(|t| {
                    let p = s.spot(k, 1.2 * s.mm, (t as f64 + 0.5) * s.mm);
                    one(p.0, p.1)
                })
                .collect()
        });
        Field { at, ends }
    }
}

/// The box these four sides make, and how good it is.
fn judge(s: &Small, field: &Field, q: &[Side; 4]) -> Option<(PageBox, f64)> {
    let mm = s.mm;
    let (mut sum, mut n) = (0.0, 0.0);
    for l in q.iter().filter_map(|s| if let Side::Line(l) = s { Some(l) } else { None }) {
        sum += l.tilt * (l.spots.len() as f64).powi(2);
        n += (l.spots.len() as f64).powi(2);
    }
    let angle = sum / n;
    let agree = |l: &Line| (l.tilt - angle).abs() < (0.35 + 20.0 / l.spots.len() as f64).min(1.5).to_radians();
    if q.iter().any(|s| matches!(s, Side::Line(l) if !agree(l))) {
        return None;
    }
    let (cx, cy) = ((s.w as f64 - 1.0) / 2.0, (s.h as f64 - 1.0) / 2.0);
    let glass = PageBox { x: cx, y: cy, w: s.w as f64, h: s.h as f64, angle };
    // Left, top, right, bottom, from the middle of the glass, along the box's own sides.
    let across = |k: usize, p: (f64, f64)| {
        let (u, v) = glass.within(p.0, p.1);
        if k % 2 == 0 { (u, v) } else { (v, u) }
    };
    let mut r = [-cx, -cy, cx, cy];
    for (k, side) in q.iter().enumerate() {
        if let Side::Line(l) = side {
            let mut d: Vec<f64> = l.spots.iter().map(|p| across(k, *p).0).collect();
            let m = d.len() / 2;
            r[k] = *d.select_nth_unstable_by(m, f64::total_cmp).1;
        }
    }
    for (k, side) in q.iter().enumerate() {
        if let Side::Unseen = side {
            // Where the outermost of the neighbours stops.
            let sign = if k < 2 { -1.0 } else { 1.0 };
            let far = [(k + 1) % 4, (k + 3) % 4].iter().filter_map(|n| if let Side::Line(l) = &q[*n] { l.spots.iter().map(|p| across(*n, *p).1 * sign).max_by(f64::total_cmp) } else { None }).max_by(f64::total_cmp)?;
            r[k] = far * sign;
        }
    }
    let (bw, bh) = (r[2] - r[0], r[3] - r[1]);
    if bw.min(bh) < 15.0 * mm {
        return None;
    }
    // How much of each side is there, and whether it goes on beyond its neighbours.
    let mut share = [0.0; 4];
    for (k, side) in q.iter().enumerate() {
        if let Side::Line(l) = side {
            let (a, b) = (r[(k + 3) % 4], r[(k + 1) % 4]);
            let (a, b) = (a.min(b), a.max(b));
            let (mut on, mut off) = (0.0, 0.0);
            for p in &l.spots {
                let t = across(k, *p).1;
                if t > a - 1.0 * mm && t < b + 1.0 * mm { on += 0.5 } else { off += 0.5 }
            }
            if l.alike && (on < 0.62 * (b - a) / mm || q.iter().any(|s| matches!(s, Side::Unseen))) {
                return None;
            }
            on += 0.35 * l.inner.iter().map(|p| across(k, *p).1).filter(|t| *t > a && *t < b).count() as f64;
            share[k] = (on / ((b - a) / mm + 2.0 * off)).min(1.0);
        }
    }
    let (sin, cos) = angle.sin_cos();
    let (mx, my) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let b = PageBox { x: cx + mx * cos - my * sin, y: cy + mx * sin + my * cos, w: bw, h: bh, angle };
    // A few scraps of line here and there are something in the picture. One
    // line alone, and nearly all of it lid, isn't much to go by either.
    let count = q.iter().filter(|s| matches!(s, Side::Line(_))).count();
    let area = bw * bh / (s.w * s.h) as f64;
    let less = |than: f64| (0..4).filter(|k| matches!(q[*k], Side::Line(_)) && share[*k] < than).count();
    if share.iter().sum::<f64>() < 0.55 * count as f64 || less(0.7) > 1 || less(0.55) > 0 || (count == 1 && area < 0.4) {
        return None;
    }
    // Outside there's only plain lid.
    let gap = 2.0 * mm;
    let out: Vec<&((f64, f64), Rgb, bool)> = field
        .at
        .iter()
        .filter(|(p, ..)| {
            let (u, v) = b.within(p.0, p.1);
            u.abs() > bw / 2.0 + gap || v.abs() > bh / 2.0 + gap
        })
        .collect();
    if out.len() < 20 {
        return None;
    }
    let lid: Rgb = std::array::from_fn(|c| {
        let mut v: Vec<f32> = out.iter().map(|o| o.1[c]).collect();
        let m = v.len() / 2;
        *v.select_nth_unstable_by(m, f32::total_cmp).1
    });
    let plain = out.iter().filter(|o| o.2 && apart(o.1, lid) < 48.0).count() as f64 / out.len() as f64;
    if plain < if count == 1 { 0.9 } else { 0.85 } {
        return None;
    }
    // Nor any writing. Dust is alone; and what touches the box is what the thing lies on, or sticks out of it.
    let guess = q.iter().position(|s| matches!(s, Side::Unseen));
    let marks: Vec<((f64, f64), f64, bool)> = out
        .iter()
        .filter(|(p, _, plain)| !plain && p.0.min(s.w as f64 - 1.0 - p.0).min(p.1).min(s.h as f64 - 1.0 - p.1) > 4.0 * mm)
        .map(|(p, ..)| {
            let (u, v) = b.within(p.0, p.1);
            let over = [-u - bw / 2.0, -v - bh / 2.0, u - bw / 2.0, v - bh / 2.0];
            (*p, over.iter().copied().fold(0.0, f64::max), guess.is_some_and(|k| over[k] > 0.0))
        })
        .collect();
    if marks.len() > 400 {
        return None;
    }
    let near = |a: &(f64, f64), b: &(f64, f64), d: f64| (a.0 - b.0).hypot(a.1 - b.1) < d * mm;
    let mut touch: Vec<bool> = marks.iter().map(|(_, over, guessed)| *over < 3.6 * mm && !guessed).collect();
    let mut stack: Vec<usize> = (0..marks.len()).filter(|i| touch[*i]).collect();
    while let Some(i) = stack.pop() {
        for n in 0..marks.len() {
            if !touch[n] && near(&marks[i].0, &marks[n].0, 2.3) {
                touch[n] = true;
                stack.push(n);
            }
        }
    }
    let free: Vec<(f64, f64)> = marks.iter().zip(&touch).filter(|(_, t)| !**t).map(|(m, _)| m.0).collect();
    // Good lines stand on their own, unless there's a good deal of it.
    let most = if less(0.7) == 0 { 60 } else { 12 };
    if free.iter().filter(|a| free.iter().filter(|b| near(a, b, 5.0)).count() > 4).count() > most {
        return None;
    }
    // At the end of the glass there must be something other than lid, or a line that runs right up to it.
    for (k, side) in q.iter().enumerate() {
        if let Side::End = side {
            let (a, b) = (r[(k + 3) % 4], r[(k + 1) % 4]);
            let (a, b) = (a.min(b), a.max(b));
            let (mut there, mut all) = (0.0, 0.0);
            for (p, c, plain) in &field.ends[k] {
                let t = across(k, *p).1;
                if t > a && t < b {
                    all += 1.0;
                    if !plain || apart(*c, lid) > 20.0 {
                        there += 1.0;
                    }
                }
            }
            let reaches = |n: usize| match &q[n] {
                Side::Line(l) => l.spots.iter().any(|p| (across(n, *p).1 - r[k]).abs() < 4.0 * mm),
                _ => false,
            };
            let met = if reaches((k + 1) % 4) || reaches((k + 3) % 4) { 0.6 } else { 0.0 };
            share[k] = if all > 0.0 { f64::max(there / all, met) } else { met };
        }
    }
    let weak = share.iter().filter(|s| **s < 0.3).count();
    let total: f64 = share.iter().sum();
    if weak > 1 || total < 2.0 {
        return None;
    }
    Some((b, total + 2.0 * plain + 0.4 * area))
}
