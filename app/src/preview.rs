//! A quick, coarse look at the whole glass, to choose what to scan. Then only
//! that part is scanned, plus a little around it, and the box is fitted onto it
//! by matching the two pictures: scanners are a few millimetres off about where
//! the glass begins.

use flatterscan::{find_edges, PageBox};
use image::{imageops, GrayImage, RgbImage};

use crate::scanner::Caps;
use crate::sheet::{level, Sheet};

/// Scanned around the box, in 300ths of an inch (5 mm).
const SPARE: f64 = 59.0;

#[derive(Clone)]
pub struct Look {
    pub sheet: Sheet,
    /// The box and the turn that were worked out, not chosen by hand.
    pub found: (Option<PageBox>, u32),
    /// How much of the glass was left off at the left and the top, in its pixels, if it's the same all around.
    pub short: (f64, f64),
}

/// The coarsest resolution that still shows enough.
pub fn coarse(caps: &Caps) -> u32 {
    caps.dpis.iter().copied().filter(|d| *d >= 75).min_by_key(|d| d.abs_diff(100)).or(caps.dpis.last().copied()).unwrap_or(100)
}

impl Look {
    pub fn new(sheet: Sheet, caps: &Caps) -> Look {
        let short = |all: u32, got: u32| ((all * sheet.dpi / 300) as f64 - got as f64).max(0.0) / 2.0;
        let short = (short(caps.max_w, sheet.size.0), short(caps.max_h, sheet.size.1));
        Look { found: (sheet.area, sheet.turn), short, sheet }
    }

    /// The part of the glass to scan for the box: where it starts, and its size, in 300ths of an inch.
    pub fn part(&self, caps: &Caps) -> Option<((u32, u32), (u32, u32))> {
        let b = level(self.sheet.area.as_ref()?, self.sheet.size);
        let k = 300.0 / self.sheet.dpi as f64;
        let ends = |mid: f64, long: f64, short: f64, most: u32| {
            let a = ((mid - long / 2.0 + short) * k - SPARE).floor().clamp(0.0, most as f64 - 16.0);
            let z = ((mid + long / 2.0 + short) * k + SPARE).ceil().clamp(a + 16.0, most as f64);
            (a as u32, (z - a) as u32)
        };
        let (x, w) = ends(b.x, b.w, self.short.0, caps.max_w);
        let (y, h) = ends(b.y, b.h, self.short.1, caps.max_h);
        Some(((x, y), (w, h)))
    }

    /// The box on the scan of that part. `coarse` is the preview's own picture, `from` where the part starts.
    pub fn fit(&self, coarse: &RgbImage, scan: &RgbImage, dpi: u32, from: (u32, u32)) -> Option<PageBox> {
        let b = self.sheet.area?;
        let k = self.sheet.dpi as f64 / dpi as f64;
        let size = (((scan.width() as f64 * k).round() as u32).max(1), ((scan.height() as f64 * k).round() as u32).max(1));
        let small = imageops::grayscale(&imageops::thumbnail(scan, size.0, size.1));
        let guess = |v: u32, short: f64| v as f64 * self.sheet.dpi as f64 / 300.0 - short;
        let (x, y) = find(&imageops::grayscale(coarse), &small, (guess(from.0, self.short.0), guess(from.1, self.short.1)), self.sheet.dpi);
        let on = PageBox { x: (b.x - x) / k, y: (b.y - y) / k, w: b.w / k, h: b.h / k, angle: b.angle };
        if self.found.0 != Some(b) {
            return Some(on);
        }
        // Nobody touched the box, so look for the edges again on the better picture. They must be about there.
        let near = 2.5 / 25.4 * dpi as f64;
        let again = find_edges(scan, Some(dpi as f32)).filter(|a| a.corners().iter().zip(on.corners()).all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < near));
        Some(again.unwrap_or(on))
    }
}

/// Where in `big` the picture `part` begins, within 4 mm of `about`.
fn find(big: &GrayImage, part: &GrayImage, about: (f64, f64), dpi: u32) -> (f64, f64) {
    let far = (4.0 / 25.4 * dpi as f64).ceil() as i64;
    let (ax, ay) = (about.0.round() as i64, about.1.round() as i64);
    let step = ((part.width() as u64 * part.height() as u64 / 40_000) as f64).sqrt().max(1.0) as usize;
    let off = |dx: i64, dy: i64| {
        let (mut sum, mut n) = (0u64, 0u64);
        for y in (0..part.height()).step_by(step) {
            for x in (0..part.width()).step_by(step) {
                let (bx, by) = (x as i64 + ax + dx, y as i64 + ay + dy);
                if bx >= 0 && by >= 0 && bx < big.width() as i64 && by < big.height() as i64 {
                    sum += part.get_pixel(x, y)[0].abs_diff(big.get_pixel(bx as u32, by as u32)[0]) as u64;
                    n += 1;
                }
            }
        }
        sum as f64 / n.max(1) as f64
    };
    let mut best = (f64::MAX, 0, 0);
    for dy in -far..=far {
        for dx in -far..=far {
            // A nudge towards where it's expected, for when there's little to go by.
            let o = off(dx, dy) + 0.02 * ((dx * dx + dy * dy) as f64).sqrt();
            if o < best.0 {
                best = (o, dx, dy);
            }
        }
    }
    let (_, dx, dy) = best;
    // Between pixels: the bottom of the V.
    let between = |a: f64, b: f64, c: f64| {
        let d = a.max(c) - b;
        if d > 0.01 { ((a - c) / (2.0 * d)).clamp(-0.5, 0.5) } else { 0.0 }
    };
    let mid = off(dx, dy);
    ((ax + dx) as f64 + between(off(dx - 1, dy), mid, off(dx + 1, dy)), (ay + dy) as f64 + between(off(dx, dy - 1), mid, off(dx, dy + 1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// A glass at 300 dpi with a patterned photo; the preview starts 2 mm in, unlike what's expected.
    #[test]
    fn the_box_lands_on_the_photo() {
        let (px, py, pw, ph) = (700u32, 1100u32, 1200u32, 900u32);
        let glass = RgbImage::from_fn(2550, 3507, |x, y| {
            if x >= px && y >= py && x < px + pw && y < py + ph {
                let v = 40 + ((x / 37 * 53 + y / 41 * 91) % 150) as u8;
                Rgb([v, v / 2 + 20, 90])
            } else {
                Rgb([254; 3])
            }
        });
        let seen = imageops::crop_imm(&glass, 21, 33, 2496, 3456).to_image();
        let coarse = imageops::thumbnail(&seen, 832, 1152);
        let caps = Caps { max_w: 2550, max_h: 3507, dpis: vec![100, 300], ..Default::default() };
        let area = |x: f64, y: f64, w: f64, h: f64| PageBox { x: (x + w / 2.0 - 21.0) / 3.0, y: (y + h / 2.0 - 33.0) / 3.0, w: w / 3.0, h: h / 3.0, angle: 0.0 };
        let sheet = |a| Sheet { file: String::new(), size: (832, 1152), dpi: 100, turn: 0, area: Some(a), white: false, level: 0.4, spread: false, mirror: false, smooth: false };
        // By hand: part of the photo. And found: the whole of it.
        for (x, y, w, h, by_hand) in [(800.0, 1200.0, 600.0, 500.0, true), (700.0, 1100.0, 1200.0, 900.0, false)] {
            let mut look = Look::new(sheet(area(x, y, w, h)), &caps);
            if by_hand {
                look.found.0 = None;
            }
            let (from, size) = look.part(&caps).unwrap();
            assert!((from.0 as f64) < x - 30.0 && (from.1 as f64) < y - 30.0 && ((from.0 + size.0) as f64) > x + w + 30.0 && size.0 < w as u32 + 140);
            let scan = imageops::crop_imm(&glass, from.0, from.1, size.0, size.1).to_image();
            let b = look.fit(&coarse, &scan, 300, from).unwrap();
            let c = b.corners()[0];
            let at = (c.0 + from.0 as f64, c.1 + from.1 as f64);
            assert!((at.0 - x).abs() < 3.0 && (at.1 - y).abs() < 3.0 && (b.w - w).abs() < 4.0, "{at:?} should be {x},{y}; {b:?}");
        }
        assert_eq!(super::coarse(&Caps { dpis: vec![75, 100, 300], ..Default::default() }), 100);
        assert_eq!(super::coarse(&Caps { dpis: vec![200, 300], ..Default::default() }), 200);
    }
}
