//! One scan and what's to be done to it. The scan's own file is never changed:
//! cropping, turning and whitening happen when it's shown and when it's saved.

use anyhow::{Context, Result};
use flatterscan::{cut_page, descreen, find_outline, find_page, text_tilt, text_turns, whiten, PageBox};
use image::{imageops, DynamicImage, RgbImage};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    /// Its file's name in the waiting folder.
    pub file: String,
    /// Pixels, as scanned.
    pub size: (u32, u32),
    pub dpi: u32,
    /// Shown turned clockwise: 0, 90, 180 or 270.
    pub turn: u32,
    #[serde(with = "as_list")]
    pub area: Option<PageBox>,
    pub white: bool,
    /// How much fades along with the paper, 0 to 1.
    pub level: f32,
    /// Looks like an open book.
    #[serde(default)]
    pub spread: bool,
    /// Flipped left to right, as seen once it's turned.
    #[serde(default)]
    pub mirror: bool,
    /// Printing dots taken out.
    #[serde(default)]
    pub smooth: bool,
}

/// What to do to a fresh scan without being asked.
#[derive(Clone, Copy, Debug)]
pub struct Auto {
    pub edges: bool,
    pub upright: bool,
    pub straighten: bool,
}

mod as_list {
    use super::PageBox;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(b: &Option<PageBox>, s: S) -> Result<S::Ok, S::Error> {
        b.map(|b| [b.x, b.y, b.w, b.h, b.angle]).serialize(s)
    }
    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Option<PageBox>, D::Error> {
        Ok(Option::<[f64; 5]>::deserialize(d)?.map(|[x, y, w, h, angle]| PageBox { x, y, w, h, angle }))
    }
}

pub fn open(file: &Path) -> Result<DynamicImage> {
    let mut r = image::ImageReader::open(file)?.with_guessed_format()?;
    // A whole glass at 1200 dpi is about 400 MB unpacked.
    let mut most = image::Limits::default();
    most.max_alloc = Some(2 << 30);
    r.limits(most);
    r.decode().with_context(|| format!("couldn't read {} as a picture", file.file_name().unwrap_or_default().to_string_lossy()))
}

/// The box around what's on the glass. The first way knows paper on a white lid
/// very well; the other takes any lid, or none, but is less exact.
pub fn edges(img: &RgbImage, dpi: u32) -> Option<PageBox> {
    let all = img.width() as f64 * img.height() as f64;
    let first = find_page(img, Some(dpi as f32));
    if first.is_some_and(|b| b.w * b.h < 0.9 * all) {
        return first;
    }
    find_outline(img, Some(dpi as f32)).or(first)
}

/// The box and the turn for a fresh scan.
pub fn look_at(img: &RgbImage, dpi: u32, auto: Auto) -> (Option<PageBox>, u32) {
    let d = dpi as f32;
    let mut area = if auto.edges { edges(img, dpi) } else { None };
    match &mut area {
        // The paper's own edges say how straight it lies.
        Some(b) if !auto.straighten => *b = level(b, img.dimensions()),
        Some(_) => {}
        None if auto.straighten => {
            area = text_tilt(img, d).filter(|a| a.to_degrees().abs() >= 0.15).map(|angle| {
                let (w, h) = (img.width() as f64, img.height() as f64);
                PageBox { x: w / 2.0, y: h / 2.0, w, h, angle }
            })
        }
        None => {}
    }
    let turn = if auto.upright { text_turns(img, d).unwrap_or(0) as u32 * 90 } else { 0 };
    (area, turn)
}

/// The level box around a tilted one.
pub fn level(b: &PageBox, size: (u32, u32)) -> PageBox {
    let c = b.corners();
    let ends = |v: [f64; 4], most: f64| (v.iter().copied().fold(f64::MAX, f64::min).max(0.0), v.iter().copied().fold(0.0, f64::max).min(most));
    let (x0, x1) = ends(c.map(|p| p.0), size.0 as f64);
    let (y0, y1) = ends(c.map(|p| p.1), size.1 as f64);
    PageBox { x: (x0 + x1) / 2.0, y: (y0 + y1) / 2.0, w: x1 - x0, h: y1 - y0, angle: 0.0 }
}

pub fn turned(img: RgbImage, turn: u32, mirror: bool) -> RgbImage {
    let img = match turn {
        90 => imageops::rotate90(&img),
        180 => imageops::rotate180(&img),
        270 => imageops::rotate270(&img),
        _ => img,
    };
    if mirror { imageops::flip_horizontal(&img) } else { img }
}

impl Sheet {
    /// Turns it clockwise as it's seen (a mirrored one turns the other way inside).
    pub fn turn_by(&mut self, deg: u32) {
        self.turn = (self.turn + if self.mirror { 360 - deg } else { deg }) % 360;
    }

    /// Descreened, cropped and whitened, not yet turned. `img` may be a smaller
    /// copy of the scan; that's too coarse to show any dots.
    pub fn cut(&self, img: &RgbImage) -> RgbImage {
        let clean = if self.smooth && img.dimensions() == self.size { descreen(img, self.dpi as f32) } else { None };
        let img = clean.as_ref().unwrap_or(img);
        let k = img.width() as f64 / self.size.0 as f64;
        let cut = match &self.area {
            Some(b) => cut_page(img, &PageBox { x: b.x * k, y: b.y * k, w: b.w * k, h: b.h * k, angle: b.angle }),
            None => img.clone(),
        };
        if self.white { whiten(&cut, self.dpi as f32 * k as f32, self.level) } else { cut }
    }

    /// Measures the paper for whitening parts of `img`, a full-size copy: the
    /// measurer, and the corner it counts from.
    pub fn whitener(&self, img: &RgbImage) -> (flatterscan::Whitener, i64, i64) {
        let whole = PageBox { x: self.size.0 as f64 / 2.0, y: self.size.1 as f64 / 2.0, w: self.size.0 as f64, h: self.size.1 as f64, angle: 0.0 };
        let b = level(&self.area.unwrap_or(whole), self.size);
        let (x, y) = ((b.x - b.w / 2.0) as u32, (b.y - b.h / 2.0) as u32);
        let part = imageops::crop_imm(img, x, y, (b.w as u32).max(1), (b.h as u32).max(1)).to_image();
        (flatterscan::Whitener::new(&part, self.dpi as f32, self.level), x as i64, y as i64)
    }

    /// The whole scan as shown behind the crop box: whitened where it's kept.
    pub fn behind(&self, img: &RgbImage) -> RgbImage {
        let mut out = img.clone();
        if self.white {
            let k = img.width() as f64 / self.size.0 as f64;
            let whole = PageBox { x: self.size.0 as f64 / 2.0, y: self.size.1 as f64 / 2.0, w: self.size.0 as f64, h: self.size.1 as f64, angle: 0.0 };
            let b = level(&self.area.unwrap_or(whole), self.size);
            let (x, y) = (((b.x - b.w / 2.0) * k) as u32, ((b.y - b.h / 2.0) * k) as u32);
            let part = imageops::crop_imm(img, x, y, (b.w * k) as u32, (b.h * k) as u32).to_image();
            if part.width() > 0 && part.height() > 0 {
                imageops::replace(&mut out, &whiten(&part, self.dpi as f32 * k as f32, self.level), x as i64, y as i64);
            }
        }
        out
    }

    /// Width and height in millimetres as it will be saved.
    pub fn mm(&self) -> (f64, f64) {
        let (w, h) = self.area.map(|b| (b.w, b.h)).unwrap_or((self.size.0 as f64, self.size.1 as f64));
        let mm = |px: f64| px * 25.4 / self.dpi as f64;
        if self.turn % 180 == 90 { (mm(h), mm(w)) } else { (mm(w), mm(h)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered() {
        let s = Sheet { file: "a.jpg".into(), size: (10, 20), dpi: 300, turn: 90, area: Some(PageBox { x: 1.0, y: 2.0, w: 3.0, h: 4.0, angle: 0.5 }), white: true, level: 0.4, spread: true, mirror: true, smooth: true };
        assert_eq!(serde_json::from_str::<Sheet>(&serde_json::to_string(&s).unwrap()).unwrap(), s);
    }

    #[test]
    fn smaller_copy_cuts_the_same_part() {
        let img = RgbImage::from_fn(800, 600, |x, y| image::Rgb([if x > 400 && y > 300 { 255 } else { 0 }; 3]));
        let s = Sheet { file: String::new(), size: (800, 600), dpi: 100, turn: 0, area: Some(PageBox { x: 600.0, y: 450.0, w: 300.0, h: 200.0, angle: 0.0 }), white: false, level: 0.0, spread: false, mirror: false, smooth: false };
        assert_eq!(s.cut(&img).dimensions(), (300, 200));
        let small = s.cut(&imageops::thumbnail(&img, 400, 300));
        assert_eq!(small.dimensions(), (150, 100));
        assert!(small.pixels().all(|p| p.0[0] > 250));
    }

    #[test]
    fn turning_a_mirrored_one() {
        // Whatever the order of clicks, a turn right is a turn right as seen.
        let img = RgbImage::from_fn(3, 2, |x, y| image::Rgb([(x * 10 + y) as u8; 3]));
        let mut s = Sheet { file: String::new(), size: (3, 2), dpi: 100, turn: 90, area: None, white: false, level: 0.0, spread: false, mirror: true, smooth: false };
        let before = turned(img.clone(), s.turn, s.mirror);
        s.turn_by(90);
        assert_eq!(turned(img, s.turn, s.mirror), imageops::rotate90(&before));
    }
}
