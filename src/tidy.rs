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

/// The paper on a page scanned with the lid open: whatever is round it is
/// dark. `None` if there's nothing dark along any side, or too little white
/// paper to go by.
pub fn paper_in_dark(img: &RgbImage, dpi: f32) -> Option<crate::PageBox> {
    let f = (dpi / 50.0).max(1.0);
    let g = Gray::shrunk(img, f);
    if g.w < 40 || g.h < 40 {
        return None;
    }
    let white = percentile(&mut g.px.clone(), 0.95);
    if white < 170.0 {
        return None;
    }
    let bright: Vec<bool> = g.px.iter().map(|v| *v > 0.86 * white).collect();
    // Rows with paper in them, then columns, looking only at those rows.
    let span = |n: usize, share: &dyn Fn(usize) -> f32| -> Option<(usize, usize)> {
        let on: Vec<bool> = (0..n).map(|i| share(i) > 0.18).collect();
        let (a, b) = (on.iter().position(|v| *v)?, on.iter().rposition(|v| *v)?);
        // Mostly paper in between, or it isn't one page.
        (on[a..=b].iter().filter(|v| **v).count() * 10 > (b - a + 1) * 7).then_some((a, b + 1))
    };
    let (y0, y1) = span(g.h, &|y| (0..g.w).filter(|x| bright[y * g.w + x]).count() as f32 / g.w as f32)?;
    let (x0, x1) = span(g.w, &|x| (y0..y1).filter(|y| bright[y * g.w + x]).count() as f32 / (y1 - y0) as f32)?;
    let mm = dpi / f / 25.4;
    // A side moves only if there's a real strip of dark there, not a bit of print or shadow.
    let least = (4.0 * mm) as usize;
    let inset = 0.6 * mm as f64;
    let side = |gap: usize, at: usize, sign: f64, end: f64| if gap > least { at as f64 + sign * inset } else { end };
    let (w, h) = (g.w as f64, g.h as f64);
    let (l, t) = (side(x0, x0, 1.0, 0.0), side(y0, y0, 1.0, 0.0));
    let (r, b) = (side(g.w - x1, x1, -1.0, w), side(g.h - y1, y1, -1.0, h));
    if (l, t, r, b) == (0.0, 0.0, w, h) || (r - l) * (b - t) < 0.2 * w * h {
        return None;
    }
    let (kx, ky) = (img.width() as f64 / w, img.height() as f64 / h);
    Some(crate::PageBox { x: (l + r) / 2.0 * kx, y: (t + b) / 2.0 * ky, w: (r - l) * kx, h: (b - t) * ky, angle: 0.0 })
}
