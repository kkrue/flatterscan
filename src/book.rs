//! Two finished pages from one or two scans of an open book.
//!
//! With two scans, turn the book around in between. The scanner's lamp shines
//! from one side, so glossy paper shows a grey glare band only on the side of
//! the fold that faces it. Turning the book gives each page one clean copy.
use crate::matching::{align, spots, Rigid};
use crate::orient::{quarter_turns, turned};
use crate::raster::{luma, percentile, smooth, Raster};
use crate::spine::{self, Spine};
use anyhow::{bail, Context, Result};
use image::RgbImage;
use rayon::prelude::*;

/// The defaults are meant to be left alone; everything can be overridden.
#[derive(Clone, Debug)]
pub struct BookOptions {
    /// Resolution of the scans. `None` guesses from a letter/A4-sized glass.
    pub dpi: Option<f32>,
    /// Clockwise quarter turns that put the first scan upright. `None` reads the text.
    pub turns: Option<u8>,
    /// Millimetres to cut at the fold: (pages with white paper there, pictures).
    pub crop_mm: (f32, f32),
    /// Widen the strip that rises to the fold. 0 is off.
    pub unsqueeze: f32,
    /// Sharpen the strip that was off the glass. 0 is off.
    pub sharpen: f32,
    /// Make near-white paper fully white.
    pub whiten: bool,
}

impl Default for BookOptions {
    fn default() -> Self {
        BookOptions { dpi: None, turns: None, crop_mm: (1.1, 4.4), unsqueeze: 0.27, sharpen: 1.0, whiten: true }
    }
}

pub struct BookPages {
    pub left: RgbImage,
    pub right: RgbImage,
    pub dpi: f32,
    /// Plain-language remarks, such as a page that ran off the glass.
    pub notes: Vec<String>,
}

/// Is this a scan of an open book? True only when the fold shows and paper
/// darkens toward it, so ordinary pages, cards and photos are left alone.
/// Works sideways and upside down.
pub fn is_spread(img: &RgbImage, dpi: Option<f32>) -> bool {
    let dpi = dpi.unwrap_or_else(|| guess_dpi(img));
    let (turns, _) = quarter_turns(img, dpi);
    // The fold runs up and down once the text is upright; try the other way
    // too, in case there was too little text to tell.
    [turns, turns + 1].iter().any(|t| {
        let img = turned(img, *t);
        let Some(spine) = spine::find(&img, dpi) else { return false };
        let s = Scan { px: Raster::from_rgb(&img), img: RgbImage::default(), spine };
        let reach = (1.42 * dpi) as usize;
        if s.page_width(Side::Left).min(s.page_width(Side::Right)) < 1.3 * reach as f32 {
            return false;
        }
        [Side::Left, Side::Right].iter().any(|side| {
            shade(&s, *side, dpi, reach).is_some_and(|sh| {
                let v: Vec<f32> = sh.average().v[0].iter().map(|p| luma(*p)).collect();
                let part = |a: f32, b: f32| {
                    let (a, b) = ((a * dpi) as usize, (b * dpi) as usize);
                    v[a..b].iter().sum::<f32>() / (b - a) as f32
                };
                // Dark at the fold, lighter a little out, flat after that.
                let (near, mid, far) = (part(0.03, 0.12), part(0.3, 0.45), part(1.1, 1.4));
                near < 0.88 * far && near < mid && mid > 0.6 * far
            })
        })
    })
}

/// Is there really a fold where one seems to be? A fold is in shadow all the
/// way down the page. The edge of a column of text or of a picture isn't:
/// there's bare paper between the lines, and above and below.
pub fn has_fold(img: &RgbImage, dpi: Option<f32>) -> bool {
    let dpi = dpi.unwrap_or_else(|| guess_dpi(img));
    let img = turned(img, quarter_turns(img, dpi).0);
    spine::find(&img, dpi).is_some_and(|s| fold_share(&img, &s, dpi) > 0.97)
}

/// How much of the way down there's a shadow at the fold.
fn fold_share(img: &RgbImage, spine: &Spine, dpi: f32) -> f32 {
    let grey = image::imageops::grayscale(img);
    let (w, h) = (grey.width() as i32, grey.height() as i32);
    let mm = dpi / 25.4;
    let row = mm.max(1.0) as i32;
    let (mut dark, mut all) = (0, 0);
    for y in (0..h - row).step_by(row as usize) {
        let x = spine.at((y + row / 2) as f64) as i32;
        // The typical level of a millimetre-high strip, a millimetre wide.
        let level = |from: f32, to: f32| -> Vec<f32> {
            let mut out = vec![];
            let mut a = from;
            while a < to {
                let (x0, x1) = (x + (a * mm) as i32, x + ((a + 0.5) * mm) as i32);
                let mut v: Vec<f32> = (y..y + row).flat_map(|y| (x0.max(0)..x1.min(w)).map(move |x| (x, y))).map(|(x, y)| grey.get_pixel(x as u32, y as u32)[0] as f32).collect();
                if !v.is_empty() {
                    out.push(percentile(&mut v, 0.5));
                }
                a += 0.5;
            }
            out
        };
        let near = level(-2.0, 2.0).into_iter().fold(f32::MAX, f32::min);
        let side = |mut v: Vec<f32>| if v.is_empty() { 0.0 } else { percentile(&mut v, 0.7) };
        let round = side(level(-16.0, -6.0)).max(side(level(6.0, 16.0)));
        // Below the book there's only the open lid.
        if round < 175.0 {
            continue;
        }
        all += 1;
        dark += (near < 0.88 * round) as i32;
    }
    if all * row < h / 4 { 0.0 } else { dark as f32 / all as f32 }
}

/// Do these two scans show the same spread (either way round)?
pub fn same_spread(a: &RgbImage, b: &RgbImage, dpi: Option<f32>) -> bool {
    let dpi = dpi.unwrap_or_else(|| guess_dpi(a));
    let (a, b) = (spots(a, dpi), spots(b, dpi));
    align(&a, &b, dpi, |_| true, |_| true).is_some_and(|(_, n)| n >= 60)
}

/// The page turned so its text reads normally. Unchanged if there's too
/// little text to be sure.
pub fn upright(img: &RgbImage, dpi: Option<f32>) -> RgbImage {
    let (turns, sure) = quarter_turns(img, dpi.unwrap_or_else(|| guess_dpi(img)));
    turned(img, if sure >= 15 { turns } else { 0 })
}

/// Is this page a full-page picture, with next to no text or bare paper?
pub fn is_picture(img: &RgbImage, dpi: Option<f32>) -> bool {
    let dpi = dpi.unwrap_or_else(|| guess_dpi(img));
    let g = crate::raster::Gray::shrunk(img, (dpi / 50.0).max(1.0));
    let paper = g.px.iter().filter(|v| **v > 200.0).count() as f32 / g.px.len() as f32;
    paper < 0.3 && quarter_turns(img, dpi).1 < 40
}

fn guess_dpi(i: &RgbImage) -> f32 {
    (i.width().max(i.height()) as f32 / 11.0).clamp(75.0, 1200.0)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Left,
    Right,
}

struct Scan {
    img: RgbImage,
    px: Raster,
    spine: Spine,
}

impl Scan {
    /// Distance from the fold onto the page, to a column.
    fn col(&self, side: Side, y: usize, d: f32) -> f32 {
        let s = self.spine.at(y as f64) as f32;
        if side == Side::Left { s - d } else { s + d }
    }

    fn page_width(&self, side: Side) -> f32 {
        let s = self.spine.at(self.px.h as f64 / 2.0) as f32;
        if side == Side::Left { s } else { self.px.w as f32 - s }
    }
}

/// Paper brightness going out from the fold: `v[y tile][distance]`, per colour.
struct Shade {
    ys: Vec<f32>,
    v: Vec<Vec<[f32; 3]>>,
}

pub fn book_pages(scans: &[RgbImage], opt: &BookOptions) -> Result<BookPages> {
    if scans.is_empty() || scans.len() > 2 {
        bail!("expected one or two scans of the same spread, got {}", scans.len());
    }
    let dpi = opt.dpi.unwrap_or_else(|| guess_dpi(&scans[0]));
    let mut notes = Vec::new();
    let mut scans = upright_all(scans, dpi, opt, &mut notes)?;
    let found: Vec<Option<Spine>> = scans.par_iter().map(|s| spine::find(s, dpi)).collect();
    let mut ready = Vec::new();
    for (i, s) in found.into_iter().enumerate() {
        let spine = s.with_context(|| format!("couldn't find the fold between the pages in scan {}", i + 1))?;
        let img = std::mem::take(&mut scans[i]);
        ready.push(Scan { px: Raster::from_rgb(&img), img, spine });
    }
    let marks: Vec<_> = ready.iter().map(|s| spots(&s.img, dpi)).collect();
    let mut make = |side: Side| -> RgbImage {
        // The base is the scan that shows more of this page.
        let base = if ready.len() == 2 && ready[1].page_width(side) > ready[0].page_width(side) { 1 } else { 0 };
        let link = (ready.len() == 2)
            .then(|| {
                let other = 1 - base;
                let keep = |s: &'_ Scan| {
                    let sp = s.spine.clone();
                    move |p: (f64, f64)| {
                        let d = if side == Side::Left { sp.at(p.1) - p.0 } else { p.0 - sp.at(p.1) };
                        d > 0.8 * dpi as f64
                    }
                };
                align(&marks[base], &marks[other], dpi, keep(&ready[base]), keep(&ready[other])).map(|(t, _)| (other, t))
            })
            .flatten();
        let name = if side == Side::Left { "left" } else { "right" };
        if ready.len() == 2 && link.is_none() {
            notes.push(format!("The two scans couldn't be lined up on the {name} page, so it comes from one scan only."));
        }
        page(&ready, base, link, side, dpi, opt)
    };
    let left = make(Side::Left);
    let right = make(Side::Right);
    let (a, b) = (left.width() as f32, right.width() as f32);
    if a.min(b) < 0.93 * a.max(b) {
        let name = if a < b { "left" } else { "right" };
        notes.push(format!("The {name} page is narrower than the other, so part of it was probably off the glass."));
    }
    Ok(BookPages { left, right, dpi, notes })
}

/// Turns every scan so the text reads normally.
fn upright_all(scans: &[RgbImage], dpi: f32, opt: &BookOptions, notes: &mut Vec<String>) -> Result<Vec<RgbImage>> {
    let votes: Vec<(u8, usize)> = scans.par_iter().map(|s| quarter_turns(s, dpi)).collect();
    // Trust the scan with the clearest text, and turn the other to match it.
    let lead = if opt.turns.is_some() { 0 } else { (0..scans.len()).max_by_key(|&i| votes[i].1).unwrap_or(0) };
    let turns = opt.turns.unwrap_or(votes[lead].0) % 4;
    if opt.turns.is_none() && votes[lead].1 < 15 {
        notes.push("There was too little text to be sure which way is up.".into());
    }
    let mut out: Vec<RgbImage> = scans.iter().map(|s| turned(s, turns)).collect();
    if scans.len() == 2 {
        let o = 1 - lead;
        let (a, b) = (spots(&out[o], dpi), spots(&out[lead], dpi));
        if let Some((t, _)) = align(&a, &b, dpi, |_| true, |_| true) {
            let q = (t.angle / std::f64::consts::FRAC_PI_2).round() as i64;
            out[o] = turned(&out[o], q.rem_euclid(4) as u8);
        } else {
            out[o] = turned(&scans[o], if opt.turns.is_some() { turns } else { votes[o].0 });
        }
    }
    Ok(out)
}

fn page(scans: &[Scan], base: usize, link: Option<(usize, Rigid)>, side: Side, dpi: f32, opt: &BookOptions) -> RgbImage {
    let s = &scans[base];
    let (w, h) = (s.px.w, s.px.h);
    let reach = (1.42 * dpi) as usize; // how far out the page can still be off the glass
    let own = shade(s, side, dpi, reach);
    let paper = own.is_some();
    // A picture page has no white paper to measure. The facing page rises the
    // same way, so borrow its shape, from the scan where it faced the lamp alike.
    let flip = if side == Side::Left { Side::Right } else { Side::Left };
    let borrowed = || {
        let from = link.map_or(base, |(o, _)| o);
        shade(&scans[from], flip, dpi, reach).map(|s| s.average())
    };
    let shape = own.as_ref().map(|s| s.average()).or_else(borrowed);

    let mut flat = lit(s, side, own.as_ref().or(shape.as_ref()), if paper { 1.0 } else { 0.6 }, reach);
    if let Some((o, t)) = link {
        let os = &scans[o];
        let oshade = if paper { shade(os, side, dpi, reach) } else { None };
        let olit = lit(os, side, oshade.as_ref().or(shape.as_ref()), if paper { 1.0 } else { 0.6 }, reach);
        merge(&mut flat, s, side, &olit, &t, dpi);
    }
    if paper {
        // Second look, now that the big shadow is gone, for what's left of it.
        let rest = Scan { img: RgbImage::default(), px: flat, spine: s.spine.clone() };
        let left_over = shade(&rest, side, dpi, reach);
        flat = lit(&rest, side, left_over.as_ref(), 1.0, reach);
    }

    // Un-squeeze. The darker the paper, the further it was off the glass and
    // the more of it was packed into each scanned dot.
    let lift: Vec<f32> = match &shape {
        Some(sh) => {
            let v = &sh.v[0];
            let flat_level = luma(v[reach - 1]).max(1.0);
            (0..reach).map(|d| if d as f32 > 0.86 * dpi { 0.0 } else { (1.0 - luma(v[d]) / flat_level).clamp(0.0, 0.7) }).collect()
        }
        None => vec![0.0; reach],
    };
    let mut cum = vec![0f32];
    for l in &lift {
        cum.push(cum[cum.len() - 1] + 1.0 + opt.unsqueeze * l);
    }
    let gained = cum[reach] - reach as f32;
    let crop = (if paper { opt.crop_mm.0 } else { opt.crop_mm.1 } / 25.4 * dpi).round() as usize;
    let edge = match side {
        Side::Left => (0..h).map(|y| s.spine.at(y as f64) as f32).fold(f32::MIN, f32::max),
        Side::Right => w as f32 - (0..h).map(|y| s.spine.at(y as f64) as f32).fold(f32::MAX, f32::min),
    };
    let width = ((edge + gained) as usize).saturating_sub(crop).max(1);
    // For each finished column, the scanned distance from the fold.
    let src: Vec<f32> = (0..width)
        .map(|i| {
            let d = (i + crop) as f32;
            if d >= cum[reach] {
                return d - gained;
            }
            let k = cum.partition_point(|&c| c <= d).max(1) - 1;
            k as f32 + (d - cum[k]) / (cum[k + 1] - cum[k])
        })
        .collect();
    let mut out = Raster { w: width, h, px: vec![[0.0; 3]; width * h] };
    out.px.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        for (i, d) in src.iter().enumerate() {
            let p = flat.sample_row(s.col(side, y, *d), y);
            row[if side == Side::Left { width - 1 - i } else { i }] = p;
        }
    });

    if opt.sharpen > 0.0 && shape.is_some() {
        let u = dpi / 233.0;
        let (fine, wide) = (out.blur(1.3 * u), out.blur(3.0 * u));
        let peak = if paper { 1.0 } else { 0.8 };
        out.px.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
            for (i, d) in src.iter().enumerate() {
                let k = opt.sharpen * peak * ((0.79 - d / dpi) / 0.4).clamp(0.0, 1.0);
                if k <= 0.0 {
                    break;
                }
                let x = if side == Side::Left { width - 1 - i } else { i };
                let (a, b) = (fine.px[y * width + x], wide.px[y * width + x]);
                (0..3).for_each(|c| row[x][c] += k * (1.3 * (row[x][c] - a[c]) + 0.9 * (a[c] - b[c])));
            }
        });
    }
    if opt.whiten && paper {
        let level = shape.as_ref().map_or(0.0, |s| luma(s.v[0][reach - 1]));
        if level > 225.0 {
            let top = level - 12.0;
            out.px.par_iter_mut().for_each(|p| p.iter_mut().for_each(|v| *v = (*v - 6.0) * 255.0 / (top - 6.0)));
        }
    }
    out.to_rgb()
}

/// Measures the paper going out from the fold. `None` if there's no white
/// paper to see there, as on a full-page picture.
fn shade(s: &Scan, side: Side, dpi: f32, reach: usize) -> Option<Shade> {
    let tile = (0.26 * dpi) as usize;
    let mut tiles: Vec<(f32, Vec<[f32; 3]>)> = (0..s.px.h.saturating_sub(tile) / (tile / 2))
        .into_par_iter()
        .map(|t| {
            let y0 = t * (tile / 2);
            let v = (0..reach)
                .map(|d| {
                    let mut c = [vec![], vec![], vec![]];
                    for y in y0..y0 + tile {
                        let x = s.col(side, y, d as f32 + 1.0).round();
                        if x < 0.0 || x >= s.px.w as f32 {
                            continue;
                        }
                        let p = s.px.px[y * s.px.w + x as usize];
                        (0..3).for_each(|i| c[i].push(p[i]));
                    }
                    [0, 1, 2].map(|i| percentile(&mut c[i], 0.8))
                })
                .collect();
            ((y0 + tile / 2) as f32, v)
        })
        .collect();
    let inner = (0.12 * dpi) as usize;
    let best: Vec<f32> = (0..reach).map(|d| percentile(&mut tiles.iter().map(|t| luma(t.1[d])).collect::<Vec<_>>(), 0.8)).collect();
    let far = best[reach * 2 / 3..].iter().sum::<f32>() / (reach - reach * 2 / 3) as f32;
    if far < 165.0 {
        return None;
    }
    // Keep bands that are bare paper the whole way; pictures and boxes drop out.
    tiles.retain(|t| {
        let ok = (inner..reach).filter(|&d| luma(t.1[d]) > 0.93 * best[d]).count();
        ok as f32 > 0.94 * (reach - inner) as f32
    });
    if tiles.len() < 4 {
        return None;
    }
    let mut v: Vec<Vec<[f32; 3]>> = tiles.iter().map(|t| across(&t.1, dpi / 58.0)).collect();
    // Even it out down the page too.
    let ys: Vec<f32> = tiles.iter().map(|t| t.0).collect();
    let raw = v.clone();
    for (i, row) in v.iter_mut().enumerate() {
        let k: Vec<f32> = ys.iter().map(|y| (-((y - ys[i]) / (0.2 * dpi)).powi(2) / 2.0).exp()).collect();
        let sum: f32 = k.iter().sum();
        for (d, p) in row.iter_mut().enumerate() {
            *p = [0, 1, 2].map(|c| raw.iter().zip(&k).map(|(r, k)| r[d][c] * k).sum::<f32>() / sum);
        }
    }
    Some(Shade { ys, v })
}

fn across(v: &[[f32; 3]], sigma: f32) -> Vec<[f32; 3]> {
    let c: Vec<Vec<f32>> = (0..3).map(|c| smooth(&v.iter().map(|p| p[c]).collect::<Vec<_>>(), sigma)).collect();
    (0..v.len()).map(|i| [c[0][i], c[1][i], c[2][i]]).collect()
}

impl Shade {
    fn average(&self) -> Shade {
        let n = self.v[0].len();
        let mid = (0..n).map(|d| [0, 1, 2].map(|c| percentile(&mut self.v.iter().map(|t| t[d][c]).collect::<Vec<_>>(), 0.5))).collect();
        Shade { ys: vec![0.0], v: vec![mid] }
    }

    fn row(&self, y: f32) -> Vec<[f32; 3]> {
        let i = self.ys.partition_point(|&t| t <= y);
        if i == 0 || i == self.ys.len() {
            return self.v[i.saturating_sub(1)].clone();
        }
        let t = (y - self.ys[i - 1]) / (self.ys[i] - self.ys[i - 1]);
        self.v[i - 1].iter().zip(&self.v[i]).map(|(a, b)| [0, 1, 2].map(|c| a[c] + t * (b[c] - a[c]))).collect()
    }
}

/// The scan with the fold's shadow lifted from one page.
fn lit(s: &Scan, side: Side, shade: Option<&Shade>, strength: f32, reach: usize) -> Raster {
    let mut out = s.px.clone();
    let Some(shade) = shade else { return out };
    out.px.par_chunks_mut(s.px.w).enumerate().for_each(|(y, row)| {
        let v = shade.row(y as f32);
        let flat = v[reach - 1];
        for (x, p) in row.iter_mut().enumerate() {
            let d = (x as f32 - s.col(side, y, 0.0)) * if side == Side::Left { -1.0 } else { 1.0 };
            if d < 0.0 || d >= (reach - 1) as f32 {
                continue;
            }
            let q = v[d as usize];
            (0..3).for_each(|c| p[c] *= 1.0 + strength * ((flat[c] / q[c].max(60.0)).max(1.0) - 1.0));
        }
    });
    out
}

/// Replaces the strip by the fold with the other scan's copy if that one has less glare.
fn merge(base: &mut Raster, s: &Scan, side: Side, other: &Raster, t: &Rigid, dpi: f32) {
    let (w, h) = (base.w, base.h);
    let strip = (1.5 * dpi) as usize;
    let fade = 0.13 * dpi;
    let edge = 0.07 * dpi;
    // Other scan's pixel and how far inside that scan it lies, by row and distance.
    let get = |y: usize, d: usize| {
        let x = s.col(side, y, d as f32);
        let (ox, oy) = t.apply(x as f64, y as f64);
        let inside = ox.min(oy).min(other.w as f64 - 1.0 - ox).min(other.h as f64 - 1.0 - oy) as f32;
        (x, ox as f32, oy as f32, inside)
    };
    // Glare lifts the darkest spots, so compare those.
    let step = (dpi / 40.0) as usize;
    let mut gain = Vec::new();
    for band in 0..12 {
        for bin in 1..10 {
            let (mut a, mut b) = (vec![], vec![]);
            for y in (band * h / 12..(band + 1) * h / 12).step_by(step) {
                for d in (bin * strip / 11..(bin + 1) * strip / 11).step_by(step / 2 + 1) {
                    let (x, ox, oy, inside) = get(y, d);
                    if inside > edge && x >= 0.0 && x < w as f32 {
                        a.push(luma(base.px[y * w + x as usize]));
                        b.push(luma(other.sample(ox, oy)));
                    }
                }
            }
            if a.len() > 20 {
                gain.push(percentile(&mut a, 0.05) - percentile(&mut b, 0.05));
            }
        }
    }
    if gain.is_empty() || gain.iter().sum::<f32>() / (gain.len() as f32) < 0.5 {
        return;
    }
    // Rows the other scan doesn't reach: subtract the glare seen in the nearest rows it does.
    let covered: Vec<bool> = (0..h).map(|y| get(y, strip / 2).3 > 2.0 * edge).collect();
    let (Some(r0), Some(r1)) = (covered.iter().position(|&c| c), covered.iter().rposition(|&c| c)) else { return };
    let glare = |rows: std::ops::Range<usize>| -> Vec<[f32; 3]> {
        let v: Vec<[f32; 3]> = (0..strip)
            .into_par_iter()
            .map(|d| {
                let mut c = [vec![], vec![], vec![]];
                for y in rows.clone().step_by(2) {
                    let (x, ox, oy, inside) = get(y, d);
                    if inside > 0.0 && x >= 0.0 && x < w as f32 - 1.0 {
                        let (p, q) = (base.px[y * w + x as usize], other.sample(ox, oy));
                        (0..3).for_each(|i| c[i].push(p[i] - q[i]));
                    }
                }
                [0, 1, 2].map(|i| percentile(&mut c[i], 0.5).max(0.0))
            })
            .collect();
        across(&v, dpi / 50.0)
    };
    let near = (0.7 * dpi) as usize;
    let top = glare(r0..(r0 + near).min(r1));
    let bottom = glare(r1.saturating_sub(near).max(r0)..r1);
    let src = base.clone();
    base.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for d in 0..strip {
            let (x, _, _, _) = get(y, d);
            let x = x.round();
            if x < 0.0 || x >= w as f32 {
                continue;
            }
            let (ox, oy) = t.apply(x as f64, y as f64);
            let inside = ox.min(oy).min(other.w as f64 - 1.0 - ox).min(other.h as f64 - 1.0 - oy) as f32;
            let across = ((strip as f32 - d as f32) / fade).clamp(0.0, 1.0);
            let k = across * ((inside - 2.0) / (2.0 * edge)).clamp(0.0, 1.0);
            let q = if k > 0.0 { other.sample(ox as f32, oy as f32) } else { [0.0; 3] };
            let g = if y < (r0 + r1) / 2 { top[d] } else { bottom[d] };
            let p = src.px[y * w + x as usize];
            row[x as usize] = [0, 1, 2].map(|c| k * q[c] + (1.0 - k) * (p[c] - across * g[c]));
        }
    });
}
