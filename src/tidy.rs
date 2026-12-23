//! Small favours for a single scan: which way its text runs, how far it's
//! tilted, and paper made white.
use crate::orient::quarter_turns;
use crate::raster::{luma, percentile, Gray};
use image::RgbImage;
use rayon::prelude::*;

/// Clockwise quarter turns (0 to 3) that put the text upright. `None` if
/// there's too little text to be sure, as on a photo.
pub fn text_turns(img: &RgbImage, dpi: f32) -> Option<u8> {
    let (turns, sure) = quarter_turns(img, dpi);
    (sure >= 15).then_some(turns)
}

/// How far the lines of text are tilted (radians, clockwise as seen), up to
/// about 7 degrees either way. Works on sideways text too. `None` if there
/// are no clear lines.
pub fn text_tilt(img: &RgbImage, dpi: f32) -> Option<f64> {
    // A photo has edges too, but they say nothing about how straight it lies.
    text_turns(img, dpi)?;
    let g = Gray::shrunk(img, (dpi / 150.0).max(1.0));
    let bg = g.box_blur(12);
    let mut ink = Vec::new();
    // The outermost bit is left out: the glass's own edge can be dark there.
    for y in 8..g.h.saturating_sub(8) {
        for x in 8..g.w.saturating_sub(8) {
            let i = y * g.w + x;
            if g.px[i] < bg.px[i] - 25.0 {
                ink.push((x as f32 - g.w as f32 / 2.0, y as f32 - g.h as f32 / 2.0));
            }
        }
    }
    if ink.len() < 1500 {
        return None;
    }
    // Enough is enough: a very full page is thinned out.
    let step = ink.len().div_ceil(150_000);
    let ink: Vec<(f32, f32)> = ink.into_iter().step_by(step).collect();
    let reach = (g.w + g.h) as f32 / 2.0;
    // How sharply the ink falls into rows when seen at this angle.
    let sharp = |deg: f64, sideways: bool| -> f64 {
        let (s, c) = (deg.to_radians().sin() as f32, deg.to_radians().cos() as f32);
        let mut rows = vec![0f64; (reach * 2.0) as usize + 2];
        for (x, y) in &ink {
            let r = if sideways { c * x + s * y } else { c * y - s * x };
            rows[(r + reach) as usize] += 1.0;
        }
        rows.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum()
    };
    let look = |sideways: bool| -> (f64, f64) {
        let coarse: Vec<(f64, f64)> = (-35..=35).into_par_iter().map(|i| i as f64 * 0.2).map(|d| (d, sharp(d, sideways))).collect();
        let best = coarse.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let mut all: Vec<f64> = coarse.iter().map(|c| c.1).collect();
        all.sort_by(f64::total_cmp);
        let fine = (-10..=10).into_par_iter().map(|i| best.0 + i as f64 * 0.02).map(|d| (d, sharp(d, sideways))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        (fine.0, fine.1 / all[all.len() / 2].max(1.0))
    };
    let (a, b) = (look(false), look(true));
    let (deg, clear) = if a.1 >= b.1 { a } else { b };
    (clear > 2.0 && deg.abs() < 6.9).then_some(deg.to_radians())
}

/// Makes the paper white: evens out its colour and fades whatever is only a
/// little darker than it, such as print showing through from the back.
/// `strength` runs from 0 (only the paper itself) to 1 (faint pencil goes too).
/// Meant for documents, not photos.
pub fn whiten(img: &RgbImage, dpi: f32, strength: f32) -> RgbImage {
    Whitener::new(img, dpi, strength).apply(img, 0, 0)
}

/// The paper's colour, measured once, to whiten any part of the scan with.
pub struct Whitener {
    tiles: Vec<[f32; 3]>,
    tw: usize,
    th: usize,
    tile: usize,
    white: f32,
}

impl Whitener {
    pub fn new(img: &RgbImage, dpi: f32, strength: f32) -> Whitener {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let tile = ((dpi * 0.4) as usize).clamp(8, w.max(h).max(8));
        let (tw, th) = (w.div_ceil(tile), h.div_ceil(tile));
        // The paper's colour, tile by tile: the brighter part of what's there.
        let mut tiles: Vec<[f32; 3]> = (0..tw * th)
            .into_par_iter()
            .map(|t| {
                let (x0, y0) = (t % tw * tile, t / tw * tile);
                let step = (tile / 24).max(1);
                let mut ch = [vec![], vec![], vec![]];
                for y in (y0..(y0 + tile).min(h)).step_by(step) {
                    for x in (x0..(x0 + tile).min(w)).step_by(step) {
                        let p = img.get_pixel(x as u32, y as u32).0;
                        (0..3).for_each(|c| ch[c].push(p[c] as f32));
                    }
                }
                ch.map(|mut v| percentile(&mut v, 0.8))
            })
            .collect();
        // A tile much darker than the page's usual paper is a picture, not paper.
        let mut l: Vec<f32> = tiles.iter().map(|t| luma(*t)).collect();
        let usual = percentile(&mut l, 0.7);
        let paper: Vec<[f32; 3]> = tiles.iter().copied().filter(|t| (luma(*t) - usual).abs() < 6.0).collect();
        let n = paper.len().max(1) as f32;
        let typical: [f32; 3] = std::array::from_fn(|c| paper.iter().map(|p| p[c]).sum::<f32>() / n);
        let odd = |t: &[f32; 3]| {
            let k = luma(*t) / luma(typical).max(1.0);
            k < 0.82 || (0..3).any(|c| (t[c] / k.max(0.01) - typical[c]).abs() > 22.0)
        };
        tiles.iter_mut().for_each(|t| if odd(t) { *t = typical });
        Whitener { tiles, tw, th, tile, white: 0.97 - 0.32 * strength.clamp(0.0, 1.0) }
    }

    /// `part` starts at `x`, `y` in the picture that was measured.
    pub fn apply(&self, part: &RgbImage, x: i64, y: i64) -> RgbImage {
        let (w, h) = part.dimensions();
        let (tw, th, tile) = (self.tw, self.th, self.tile as f32);
        let black = 0.06;
        let mut out = RgbImage::new(w, h);
        out.par_chunks_mut((w as usize * 3).max(1)).enumerate().for_each(|(py, row)| {
            let fy = ((py as i64 + y) as f32 / tile - 0.5).clamp(0.0, (th - 1) as f32);
            let (y0, ty) = (fy as usize, fy.fract());
            let y1 = (y0 + 1).min(th - 1);
            for px in 0..w as usize {
                let fx = ((px as i64 + x) as f32 / tile - 0.5).clamp(0.0, (tw - 1) as f32);
                let (x0, tx) = (fx as usize, fx.fract());
                let x1 = (x0 + 1).min(tw - 1);
                let p = part.get_pixel(px as u32, py as u32).0;
                for c in 0..3 {
                    let a = self.tiles[y0 * tw + x0][c] * (1.0 - tx) + self.tiles[y0 * tw + x1][c] * tx;
                    let b = self.tiles[y1 * tw + x0][c] * (1.0 - tx) + self.tiles[y1 * tw + x1][c] * tx;
                    let v = p[c] as f32 / (a * (1.0 - ty) + b * ty).max(1.0);
                    row[px * 3 + c] = ((v - black) / (self.white - black) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        });
        out
    }
}

/// The page on a scan made with the lid open: round it there's only the plain
/// dark grey of the lid. Works for pictures as well as print. `keep` names
/// sides to leave alone (left, top, right, bottom), such as the one at the
/// fold. `None` if there's no such grey along any other side.
pub fn page_without_lid(img: &RgbImage, dpi: f32, keep: [bool; 4]) -> Option<crate::PageBox> {
    let f = (dpi / 50.0).max(1.0);
    let small = image::imageops::thumbnail(img, (img.width() as f32 / f) as u32, (img.height() as f32 / f) as u32);
    let (w, h) = (small.width() as usize, small.height() as usize);
    if w < 40 || h < 40 {
        return None;
    }
    let px: Vec<[f32; 3]> = small.pixels().map(|p| p.0.map(f32::from)).collect();
    let mut l: Vec<f32> = px.iter().map(|p| luma(*p)).collect();
    let white = percentile(&mut l, 0.95);
    let mm = dpi / f / 25.4;
    let grey = |p: &[f32; 3]| luma(*p) < 0.75 * white && p.iter().copied().fold(0.0, f32::max) - p.iter().copied().fold(255.0, f32::min) < 16.0;
    // `d` in from a side, `s` along it, between `a` and `b`.
    let cut = |side: usize, a: usize, b: usize| -> usize {
        let deep = if side % 2 == 0 { w } else { h };
        let at = |d: usize, s: usize| match side {
            0 => px[s * w + d],
            1 => px[d * w + s],
            2 => px[s * w + w - 1 - d],
            _ => px[(h - 1 - d) * w + s],
        };
        let n = (b - a) as f32;
        // Plain: next to no difference from one spot to the next along the line.
        let lid = |d: usize| {
            let g = (a..b).filter(|s| grey(&at(d, *s))).count() as f32 / n;
            let rough = (a + 1..b).filter(|s| (luma(at(d, *s)) - luma(at(d, *s - 1))).abs() > 12.0).count() as f32 / n;
            g > 0.9 && rough < 0.08
        };
        let (mut end, mut miss) = (0, 0.0);
        for d in 0..deep * 2 / 3 {
            if lid(d) {
                (end, miss) = (d + 1, 0.0);
            } else {
                miss += 1.0;
                if miss > 1.5 * mm {
                    break;
                }
            }
        }
        if (end as f32) < 4.0 * mm {
            return 0;
        }
        // The page starts at the biggest step up in the next few millimetres
        // (the edges of the cover and of the other pages come in between).
        let level = |d: usize| (a..b).map(|s| luma(at(d.min(deep - 1), s))).sum::<f32>() / n;
        let from = end.saturating_sub(2);
        let step = (from..end + (7.0 * mm) as usize).max_by(|p, q| (level(p + 1) - level(*p)).total_cmp(&(level(q + 1) - level(*q)))).unwrap_or(end);
        (step + 1).max(end) + (0.8 * mm).ceil() as usize
    };
    // Top and bottom first: the sides are judged only where there's a page between them.
    let side = |k: usize, a: usize, b: usize| if keep[k] { 0 } else { cut(k, a, b) };
    let (t, b) = (side(1, 0, w), side(3, 0, w));
    if t + b + 20 > h {
        return None;
    }
    let (l, r) = (side(0, t, h - b), side(2, t, h - b));
    if (l, t, r, b) == (0, 0, 0, 0) || l + r + 20 > w {
        return None;
    }
    let (kx, ky) = (img.width() as f64 / w as f64, img.height() as f64 / h as f64);
    let (x0, x1, y0, y1) = (l as f64 * kx, (w - r) as f64 * kx, t as f64 * ky, (h - b) as f64 * ky);
    Some(crate::PageBox { x: (x0 + x1) / 2.0, y: (y0 + y1) / 2.0, w: x1 - x0, h: y1 - y0, angle: 0.0 })
}
