//! Joins overlapping scans of something bigger than the glass: a map, a
//! poster, a calendar page. Pieces may be in any order and turned any way.
//!
//! Every pair is matched, all pieces are then placed together (so errors
//! don't add up from one to the next), and the result is painted from whichever
//! piece saw each spot farthest from its own edge, where paper tends to lift.
use crate::matching::{align_with, spots, Rigid};
use crate::orient::{quarter_turns, turned};
use crate::raster::{cubic, Raster};
use anyhow::{bail, Result};
use image::RgbImage;
use rayon::prelude::*;

#[derive(Clone, Debug)]
pub struct StitchOptions {
    /// Resolution of the scans. `None` guesses from a letter/A4-sized glass.
    pub dpi: Option<f32>,
    /// Clockwise quarter turns for the result, counted from the first piece.
    /// `None` reads the text, and leaves it as it lay if there's too little.
    pub turns: Option<u8>,
    /// Cut away the bare glass around the sheet, if its edges can be told.
    pub trim: bool,
}

impl Default for StitchOptions {
    fn default() -> Self {
        StitchOptions { dpi: None, turns: None, trim: true }
    }
}

pub struct Stitched {
    pub image: RgbImage,
    pub dpi: f32,
    /// Pieces that matched none of the others, by position.
    pub left_out: Vec<usize>,
    /// How well the pieces agree where they overlap: typical error in mm.
    pub error_mm: f32,
    pub notes: Vec<String>,
}

type Pt = (f64, f64);

/// Where a piece goes: x' = a x + b y + c, y' = d x + e y + f. Nearly a plain
/// turn and shift, with a little give for a scanner whose two directions differ.
#[derive(Clone, Copy, Debug)]
struct Place([f64; 6]);

impl Place {
    fn at(&self, p: Pt) -> Pt {
        let m = &self.0;
        (m[0] * p.0 + m[1] * p.1 + m[2], m[3] * p.0 + m[4] * p.1 + m[5])
    }

    fn back(&self) -> Place {
        let [a, b, c, d, e, f] = self.0;
        let k = 1.0 / (a * e - b * d);
        Place([e * k, -b * k, (b * f - c * e) * k, -d * k, a * k, (c * d - a * f) * k])
    }

    fn of(r: &Rigid) -> Place {
        let (s, c) = r.angle.sin_cos();
        Place([c, -s, r.dx, s, c, r.dy])
    }

    fn after(&self, o: &Place) -> Place {
        let (p, q) = (&self.0, &o.0);
        Place([
            p[0] * q[0] + p[1] * q[3],
            p[0] * q[1] + p[1] * q[4],
            p[0] * q[2] + p[1] * q[5] + p[2],
            p[3] * q[0] + p[4] * q[3],
            p[3] * q[1] + p[4] * q[4],
            p[3] * q[2] + p[4] * q[5] + p[5],
        ])
    }
}

struct Link {
    a: usize,
    b: usize,
    /// Takes a spot on `a` to the same spot on `b`.
    t: Rigid,
    pts: Vec<(Pt, Pt)>,
}

pub fn stitch(pieces: &[RgbImage], opt: &StitchOptions) -> Result<Stitched> {
    if pieces.len() < 2 {
        bail!("stitching needs at least two pieces");
    }
    let dpi = opt.dpi.unwrap_or_else(|| (pieces[0].width().max(pieces[0].height()) as f32 / 11.0).clamp(75.0, 1200.0));
    let marks: Vec<_> = pieces.par_iter().map(|p| spots(p, dpi)).collect();
    let pairs: Vec<(usize, usize)> = (0..pieces.len()).flat_map(|a| (a + 1..pieces.len()).map(move |b| (a, b))).collect();
    let mut links: Vec<Link> = pairs
        .par_iter()
        .filter_map(|&(a, b)| align_with(&marks[a], &marks[b], dpi, |_| true, |_| true).map(|(t, pts)| Link { a, b, t, pts }))
        .collect();
    links.sort_by_key(|l| std::cmp::Reverse(l.pts.len()));
    let (used, places) = loop {
        let (used, first) = lay_out(pieces.len(), &links);
        if used.len() < 2 {
            bail!("none of the pieces seem to overlap; each needs to share about a fifth with its neighbour, with something printed there");
        }
        links.retain(|l| first[l.a].is_some() && first[l.b].is_some());
        let first: Vec<Place> = first.into_iter().map(|p| p.unwrap_or(Place([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]))).collect();
        let places = settle(&links, first, &used, dpi as f64);
        // A pair that disagrees with all the rest was a false match.
        let worst = links
            .iter()
            .enumerate()
            .map(|(i, l)| (i, middle(l.pts.iter().map(|(p, q)| dist(places[l.a].at(*p), places[l.b].at(*q))).collect())))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match worst {
            Some((i, off)) if off > dpi as f64 / 40.0 && links.len() >= used.len() => {
                links.remove(i);
            }
            _ => break (used, places),
        }
    };
    let error = middle(links.iter().flat_map(|l| l.pts.iter().map(|(p, q)| dist(places[l.a].at(*p), places[l.b].at(*q)))).collect());
    let ends: Vec<Vec<End>> = pieces.par_iter().map(|p| if opt.trim { paper_ends(p, dpi) } else { vec![] }).collect();
    let (mut image, mut bare) = paint(pieces, &places, &used, &ends, dpi);
    let mut notes = vec![];
    let left_out: Vec<usize> = (0..pieces.len()).filter(|i| !used.contains(i)).collect();
    if opt.trim {
        // White margins next to an edge that's known: more white is paper, not lid.
        let known = used.iter().any(|&i| ends[i].iter().any(|e| e.margin));
        if let Some(b) = (!known).then(|| crate::find_page(&image, Some(dpi))).flatten() {
            image = crate::cut_page(&image, &b);
            bare = crate::cut_page(&bare, &b);
        }
        let (x, y, w, h) = without_slivers(&bare, (3.0 / 25.4 * dpi) as u32);
        image = image::imageops::crop_imm(&image, x, y, w, h).to_image();
        bare = image::imageops::crop_imm(&bare, x, y, w, h).to_image();
    }
    let turns = match opt.turns {
        Some(t) => t,
        None => {
            let (t, sure) = quarter_turns(&image, dpi);
            if sure >= 15 { t } else { 0 }
        }
    };
    if turns % 4 != 0 {
        image = turned(&image, turns);
        bare = turned(&bare, turns);
    }
    if opt.trim {
        if let Some(place) = gap(&bare, dpi) {
            notes.push(format!("None of the pieces cover {place}, so it's blank there. Scan that part too and stitch again to fill it."));
        }
    }
    if error > dpi as f64 / 100.0 {
        notes.push("The pieces don't line up perfectly; the sheet may not have been flat.".into());
    }
    Ok(Stitched { image, dpi, left_out, error_mm: (error / dpi as f64 * 25.4) as f32, notes })
}

/// Where the paper stops on a scan and the scanner's lid begins: a spot on
/// the line, and which way is inward.
struct End {
    at: Pt,
    inward: Pt,
    /// The paper along it is bare and white.
    margin: bool,
}

impl End {
    fn inside(&self, p: Pt) -> f64 {
        (p.0 - self.at.0) * self.inward.0 + (p.1 - self.at.1) * self.inward.1
    }
}

/// The corners of the part of a scan that's paper.
fn corners(w: f64, h: f64, ends: &[End]) -> Vec<Pt> {
    let mut poly = vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
    for e in ends {
        let mut next = vec![];
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let (a, b) = (e.inside(p), e.inside(q));
            if a >= 0.0 {
                next.push(p);
            }
            if (a >= 0.0) != (b >= 0.0) {
                let t = a / (a - b);
                next.push((p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1)));
            }
        }
        poly = next;
    }
    poly
}

/// White paper that stops short of the end of the glass: past its edge there's
/// only the lid, which the edge leaves in shadow. Only a side with a long
/// straight step up to the paper, and nothing at all printed outside it, counts.
fn paper_ends(scan: &RgbImage, dpi: f32) -> Vec<End> {
    let f = (dpi / 50.0).max(1.0);
    let small = image::imageops::thumbnail(scan, (scan.width() as f32 / f) as u32, (scan.height() as f32 / f) as u32);
    let (w, h) = (small.width() as i32, small.height() as i32);
    let mm = dpi / f / 25.4;
    let grey: Vec<f32> = small.pixels().map(|p| p.0.iter().map(|&c| c as f32).sum::<f32>() / 3.0).collect();
    let mut found = vec![];
    for side in 0..4 {
        let (along, deep) = if side % 2 == 0 { (h, w) } else { (w, h) };
        // `d` in from that side, `s` along it.
        let spot = |d: i32, s: i32| match side {
            0 => (d, s),
            1 => (s, d),
            2 => (w - 1 - d, s),
            _ => (s, h - 1 - d),
        };
        let get = |d: i32, s: i32| {
            let (x, y) = spot(d.clamp(0, deep - 1), s);
            grey[(y * w + x) as usize]
        };
        let (near, far) = ((0.8 * mm).round() as i32, (3.0 * mm).round() as i32);
        let step = |d: i32, s: i32| {
            let n = (far - near + 1) as f32;
            (near..=far).map(|k| get(d + k, s) - get(d - k, s)).sum::<f32>() / n
        };
        let rows: Vec<Vec<f32>> = (0..along).step_by(3).map(|s| (0..deep).map(|d| step(d, s)).collect()).collect();
        let mut best: Option<(f32, i32, f32)> = None;
        for lean in -12..=12 {
            let lean = (lean as f32 * 0.25).to_radians().tan();
            for d in (3.0 * mm) as i32..deep * 9 / 10 {
                let (mut sum, mut hits, mut n) = (0.0, 0, 0);
                for (i, r) in rows.iter().enumerate() {
                    let at = (d as f32 + lean * (i as f32 * 3.0 - along as f32 / 2.0)).round();
                    if at >= 0.0 && (at as usize) < r.len() {
                        let v = r[at as usize];
                        n += 1;
                        sum += v.clamp(-20.0, 20.0);
                        hits += (v > 6.0) as usize;
                    }
                }
                if n * 10 > rows.len() * 9 && hits * 10 > n * 8 && best.is_none_or(|b| sum > b.0) {
                    best = Some((sum, d, lean));
                }
            }
        }
        let Some((_, d, lean)) = best else { continue };
        // Nothing out there but smooth, colourless lid.
        let (r, mut marks, mut tint, mut n) = ((1.5 * mm).round() as i32, 0, 0.0, 0);
        for s in r..along - r {
            let end = (d as f32 + lean * (s as f32 - along as f32 / 2.0) - 2.0 * mm) as i32 - r;
            for q in r..end.min(deep - r) {
                let v = get(q, s);
                let round = [get(q - r, s), get(q + r, s), get(q, s - r), get(q, s + r)];
                marks += (round.iter().all(|o| (o - v).abs() > 10.0)) as usize;
                let (x, y) = spot(q, s);
                let c = small.get_pixel(x as u32, y as u32).0;
                tint += (c.iter().max().unwrap() - c.iter().min().unwrap()) as f32;
                n += 1;
            }
        }
        if marks as f32 > 1.5 * mm * mm || tint > 12.0 * n as f32 {
            continue;
        }
        let white = (0..along)
            .filter(|&s| {
                let q = (d as f32 + lean * (s as f32 - along as f32 / 2.0) + 3.0 * mm) as i32;
                (0..(2.0 * mm) as i32).all(|k| get(q + k, s) > 232.0)
            })
            .count();
        let margin = white as i32 * 10 > along * 7;
        let up = |(x, y): (f64, f64)| ((x + 0.5) * f as f64 - 0.5, (y + 0.5) * f as f64 - 0.5);
        let (d, lean, mid) = (d as f64, lean as f64, along as f64 / 2.0);
        let c = lean.atan().cos();
        // Half a millimetre in, clear of the shadow line itself.
        let d = d + 0.5 * mm as f64;
        let (at, inward) = match side {
            0 => ((d, mid), (c, -lean * c)),
            1 => ((mid, d), (-lean * c, c)),
            2 => ((w as f64 - 1.0 - d, mid), (-c, -lean * c)),
            _ => ((mid, h as f64 - 1.0 - d), (-lean * c, -c)),
        };
        found.push(End { at: up(at), inward, margin });
    }
    found
}

/// Pieces rarely end in line, which leaves hairlines of nothing along the
/// outside. The rectangle without them; real gaps, deeper than `most`, stay.
fn without_slivers(bare: &RgbImage, most: u32) -> (u32, u32, u32, u32) {
    let (w, h) = bare.dimensions();
    let most = most.min(w / 8).min(h / 8);
    let empty = |side: usize, k: u32| -> f32 {
        let n = if side % 2 == 0 { h } else { w };
        let at = |i: u32| match side {
            0 => bare.get_pixel(k, i),
            1 => bare.get_pixel(i, k),
            2 => bare.get_pixel(w - 1 - k, i),
            _ => bare.get_pixel(i, h - 1 - k),
        };
        (0..n).filter(|&i| at(i)[0] > 127).count() as f32 / n as f32
    };
    let inset: Vec<u32> = (0..4)
        .map(|s| {
            let e: Vec<f32> = (0..=most).map(|k| empty(s, k)).collect();
            let least = e.iter().copied().fold(1.0, f32::min);
            e.iter().position(|v| *v <= least + 0.004).unwrap_or(0) as u32
        })
        .collect();
    (inset[0], inset[1], w - inset[0] - inset[2], h - inset[1] - inset[3])
}

/// Where the biggest uncovered part is, in words, if it's worth mentioning.
fn gap(bare: &RgbImage, dpi: f32) -> Option<String> {
    let (w, h) = bare.dimensions();
    let mut n = [[0usize; 3]; 3];
    // Whole 8 mm squares only: a sheet that leans a little leaves thin wedges.
    let c = ((8.0 / 25.4 * dpi) as u32).max(1);
    for y in 0..h / c {
        for x in 0..w / c {
            let empty = |i: u32, j: u32| bare.get_pixel(x * c + i * (c - 1) / 4, y * c + j * (c - 1) / 4)[0] > 127;
            if (0..5).all(|i| (0..5).all(|j| empty(i, j))) {
                n[(y * c * 3 / h) as usize][(x * c * 3 / w) as usize] += (c * c) as usize;
            }
        }
    }
    let total: usize = n.iter().flatten().sum();
    if (total as f64) < 0.002 * w as f64 * h as f64 {
        return None;
    }
    let (r, c) = (0..9).map(|i| (i / 3, i % 3)).max_by_key(|&(r, c)| n[r][c])?;
    Some(match (r, c) {
        (1, 1) => "part of the middle".into(),
        (1, c) => format!("part of the {} side", ["left", "", "right"][c]),
        (r, 1) => format!("part of the {}", ["top", "", "bottom"][r]),
        (r, c) => format!("the {} {} corner", ["upper", "", "lower"][r], ["left", "", "right"][c]),
    })
}

fn dist(a: Pt, b: Pt) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn middle(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// First guess: from the lowest-numbered piece of the biggest group outward,
/// always along the strongest match. `links` come strongest first.
fn lay_out(n: usize, links: &[Link]) -> (Vec<usize>, Vec<Option<Place>>) {
    let mut best: (Vec<usize>, Vec<Option<Place>>) = (vec![], vec![None; n]);
    let mut seen = vec![false; n];
    for start in 0..n {
        if seen[start] {
            continue;
        }
        let mut at: Vec<Option<Place>> = vec![None; n];
        at[start] = Some(Place([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]));
        while let Some(l) = links.iter().find(|l| at[l.a].is_some() != at[l.b].is_some()) {
            let t = Place::of(&l.t);
            match (at[l.a], at[l.b]) {
                (Some(a), None) => at[l.b] = Some(a.after(&t.back())),
                (None, Some(b)) => at[l.a] = Some(b.after(&t)),
                _ => {}
            }
        }
        let group: Vec<usize> = (0..n).filter(|&i| at[i].is_some()).collect();
        group.iter().for_each(|&i| seen[i] = true);
        if group.len() > best.0.len() {
            best = (group, at);
        }
    }
    best
}

/// Moves all pieces at once until the matched spots agree best. The first piece
/// stays. Each may stretch a hair, but is held close to a plain turn.
fn settle(links: &[Link], first: Vec<Place>, used: &[usize], dpi: f64) -> Vec<Place> {
    let mut at = first;
    let slot = |i: usize| used.iter().position(|&u| u == i).unwrap_or(0);
    let size = 6 * (used.len() - 1);
    for round in 0..6 {
        let mut m = vec![vec![0.0; size + 1]; size];
        let mut add = |terms: &[(usize, f64)], value: f64, weight: f64| {
            for &(i, a) in terms {
                for &(j, b) in terms {
                    m[i][j] += weight * a * b;
                }
                m[i][size] += weight * a * value;
            }
        };
        for l in links {
            let (sa, sb) = (slot(l.a), slot(l.b));
            for (p, q) in &l.pts {
                let off = dist(at[l.a].at(*p), at[l.b].at(*q));
                // Spots that disagree count for less, so a few bad ones can't pull.
                let w = 1.0 / (1.0 + (off / (dpi / 150.0)).powi(2));
                for axis in 0..2 {
                    let mut terms: Vec<(usize, f64)> = Vec::with_capacity(6);
                    let mut value = 0.0;
                    for (s, piece, pt, sign) in [(sa, l.a, p, 1.0), (sb, l.b, q, -1.0)] {
                        let k = [pt.0, pt.1, 1.0];
                        if s == 0 {
                            value -= sign * (0..3).map(|c| at[piece].0[axis * 3 + c] * k[c]).sum::<f64>();
                        } else {
                            terms.extend((0..3).map(|c| ((s - 1) * 6 + axis * 3 + c, sign * k[c])));
                        }
                    }
                    add(&terms, value, w);
                }
            }
        }
        for (s, &i) in used.iter().enumerate().skip(1) {
            // The nearest plain turn to where it is now.
            let p = &at[i].0;
            let (sin, cos) = (p[3] - p[1]).atan2(p[0] + p[4]).sin_cos();
            let hold = 60.0 * (3.0 * dpi).powi(2) * if round < 3 { 20.0 } else { 1.0 };
            for (c, v) in [(0, cos), (1, -sin), (3, sin), (4, cos)] {
                add(&[((s - 1) * 6 + c, 1.0)], v, hold);
            }
        }
        let Some(x) = solve(m) else { break };
        for (s, &i) in used.iter().enumerate().skip(1) {
            at[i] = Place(std::array::from_fn(|c| x[(s - 1) * 6 + c]));
        }
    }
    at
}

/// Gaussian elimination with pivoting.
fn solve(mut m: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let n = m.len();
    for i in 0..n {
        let p = (i..n).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs()))?;
        if m[p][i].abs() < 1e-9 {
            return None;
        }
        m.swap(i, p);
        let row = m[i].clone();
        for r in m.iter_mut().skip(i + 1) {
            let k = r[i] / row[i];
            if k != 0.0 {
                (i..=n).for_each(|c| r[c] -= k * row[c]);
            }
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        x[i] = (m[i][n] - (i + 1..n).map(|c| m[i][c] * x[c]).sum::<f64>()) / m[i][i];
    }
    Some(x)
}

/// Cubic sample from a scan.
fn pick(i: &RgbImage, x: f64, y: f64) -> [f32; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (kx, ky) = (cubic((x - x0) as f32), cubic((y - y0) as f32));
    let (w, h, raw) = (i.width() as isize, i.height() as isize, i.as_raw());
    let mut o = [0.0; 3];
    for (r, ky) in ky.iter().enumerate() {
        let yy = (y0 as isize + r as isize - 1).clamp(0, h - 1);
        for (c, kx) in kx.iter().enumerate() {
            let at = ((yy * w + (x0 as isize + c as isize - 1).clamp(0, w - 1)) * 3) as usize;
            (0..3).for_each(|j| o[j] += ky * kx * raw[at + j] as f32);
        }
    }
    o
}

/// Paints the result. Detail comes from one piece at a time, with a hairline
/// cross-fade; broad light and colour fade over a wide band, so no seam shows
/// where one scan is a bit darker. Also returns a map of what no piece covers (white).
fn paint(pieces: &[RgbImage], places: &[Place], used: &[usize], ends: &[Vec<End>], dpi: f32) -> (RgbImage, RgbImage) {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &i in used {
        let (w, h) = (pieces[i].width() as f64 - 1.0, pieces[i].height() as f64 - 1.0);
        for p in corners(w, h, &ends[i]) {
            let q = places[i].at(p);
            b = [b[0].min(q.0), b[1].min(q.1), b[2].max(q.0), b[3].max(q.1)];
        }
    }
    let (w, h) = ((b[2] - b[0]).ceil() as usize + 1, (b[3] - b[1]).ceil() as usize + 1);
    let f = (dpi / 40.0).max(1.0).round();
    // Each piece without its detail, small.
    let soft: Vec<Raster> = used
        .par_iter()
        .map(|&i| {
            let p = &pieces[i];
            let s = image::imageops::thumbnail(p, (p.width() as f32 / f) as u32, (p.height() as f32 / f) as u32);
            Raster::from_rgb(&s).blur(3.0)
        })
        .collect();
    let back: Vec<Place> = used.iter().map(|&i| places[i].back()).collect();
    let (thin, wide) = (0.02 * dpi, 0.7 * dpi);
    let mut raw = vec![255u8; w * h * 3];
    let mut bare = raw.clone();
    raw.par_chunks_mut(w * 3).zip(bare.par_chunks_mut(w * 3)).enumerate().for_each(|(y, (row, bare))| {
        let mut here: Vec<(usize, Pt, f32)> = Vec::new();
        for (x, o) in row.chunks_mut(3).enumerate() {
            here.clear();
            let mut deepest = 0.0f32;
            for (s, m) in back.iter().enumerate() {
                let p = m.at((x as f64 + b[0], y as f64 + b[1]));
                let (pw, ph) = (pieces[used[s]].width() as f64 - 1.0, pieces[used[s]].height() as f64 - 1.0);
                let d = p.0.min(p.1).min(pw - p.0).min(ph - p.1) as f32 + 1.0;
                let d = ends[used[s]].iter().fold(d, |d, e| d.min(e.inside(p) as f32));
                if d > 0.0 {
                    here.push((s, p, d));
                    deepest = deepest.max(d);
                }
            }
            if here.is_empty() {
                continue;
            }
            bare[x * 3..x * 3 + 3].fill(0);
            let mut v = [0.0f32; 3];
            let (mut st, mut sw) = (0.0, 0.0);
            // Counting its own depth too, a piece has faded out by the time it ends.
            let sharp = |d: f32| (1.0 - (deepest - d) / thin).max(0.0) * d;
            let broad = |d: f32| (1.0 - (deepest - d) / wide).max(0.0) * d * d;
            for &(_, _, d) in &here {
                st += sharp(d);
                sw += broad(d);
            }
            for &(s, p, d) in &here {
                let t = sharp(d) / st;
                let u = broad(d) / sw;
                if u == 0.0 {
                    continue;
                }
                let r = &soft[s];
                let img = &pieces[used[s]];
                let low = r.sample(
                    ((p.0 + 0.5) * r.w as f64 / img.width() as f64 - 0.5) as f32,
                    ((p.1 + 0.5) * r.h as f64 / img.height() as f64 - 0.5) as f32,
                );
                (0..3).for_each(|c| v[c] += (u - t) * low[c]);
                if t > 0.0 {
                    let q = pick(img, p.0, p.1);
                    (0..3).for_each(|c| v[c] += t * q[c]);
                }
            }
            (0..3).for_each(|c| o[c] = v[c].round().clamp(0.0, 255.0) as u8);
        }
    });
    let made = |r| RgbImage::from_raw(w as u32, h as u32, r).expect("size matches");
    (made(raw), made(bare))
}
