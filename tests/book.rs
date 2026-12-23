//! Made-up spreads with known answers, so no real book pages are needed.
use image::imageops::{rotate180, rotate270, rotate90};
use image::{Rgb, RgbImage};
use flatterscan::{book_pages, has_fold, is_picture, is_spread, same_spread, upright, BookOptions};

const DPI: f32 = 150.0;
const W: u32 = 1650;
const H: u32 = 1275;
const FOLD: f32 = 830.0;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32
    }
}

/// Two pages of letter-like marks: common baseline, mixed heights.
fn flat(picture_right: bool) -> RgbImage {
    let mut img = RgbImage::from_pixel(W, H, Rgb([250, 249, 245]));
    let mut r = Rng(77);
    let bar = |img: &mut RgbImage, x: u32, y: u32, w: u32, h: u32| {
        for yy in y..y + h {
            for xx in x..x + w {
                img.put_pixel(xx, yy, Rgb([25, 25, 28]));
            }
        }
    };
    for (x0, x1) in [(90u32, 740u32), (930, 1570)] {
        let mut base = 130;
        while base < H - 90 {
            let mut x = x0;
            while x < x1 - 12 {
                let tall = r.next() % 3 == 0;
                let h = if tall { 15 } else { 10 };
                // A stem and a foot or arm, so letters differ.
                bar(&mut img, x, base - h, 3, h);
                let arm = r.next() % (h - 2);
                bar(&mut img, x, base - 1 - arm, 6 + r.next() % 3, 2);
                x += 11;
                if r.next() % 6 == 0 {
                    x += 9;
                }
            }
            base += 28;
        }
    }
    if picture_right {
        for y in 0..H {
            for x in FOLD as u32..W {
                let (cx, cy) = (x / 37, y / 41);
                let k = Rng((cx * 7919 + cy * 104_729 + 1) as u64 * 0x9E37_79B9).next() % 90;
                img.put_pixel(x, y, Rgb([20 + k as u8, 12 + (k / 2) as u8, 14]));
            }
        }
    }
    img
}

/// What a scanner does near the fold: shadow, and glare on one side of it.
fn scanned(page: &RgbImage, glare_left: bool) -> RgbImage {
    RgbImage::from_fn(W, H, |x, y| {
        let d = (x as f32 - FOLD).abs();
        let lit = 1.0 - 0.55 * (-(d / 55.0).powi(2)).exp();
        let faces = (x as f32) < FOLD;
        let glare = if faces == glare_left { 60.0 * (-((d - 80.0) / 18.0).powi(2)).exp() } else { 0.0 };
        let crease = if d < 2.0 { 0.35 } else { 1.0 };
        Rgb(page.get_pixel(x, y).0.map(|v| (v as f32 * lit * crease + glare).min(255.0) as u8))
    })
}

fn opt() -> BookOptions {
    BookOptions { dpi: Some(DPI), ..Default::default() }
}

fn mean(img: &RgbImage, xs: std::ops::Range<u32>, ys: std::ops::Range<u32>) -> f32 {
    let mut s = 0.0;
    let mut n = 0.0;
    for y in ys {
        for x in xs.clone() {
            s += img.get_pixel(x, y)[1] as f32;
            n += 1.0;
        }
    }
    s / n
}

#[test]
fn two_white_pages_any_way_round() {
    let a = scanned(&flat(false), true);
    let b = scanned(&flat(false), false);
    let upright = book_pages(&[a.clone(), rotate180(&b)], &opt()).unwrap();
    assert!(upright.notes.is_empty(), "{:?}", upright.notes);
    // The fold is where we put it, give or take the crop and the stretch.
    assert!((upright.left.width() as f32 - FOLD).abs() < 14.0, "left is {} wide", upright.left.width());
    assert!((upright.right.width() as f32 - (W as f32 - FOLD)).abs() < 14.0, "right is {} wide", upright.right.width());
    // The shadow is gone right up to the fold.
    let w = upright.left.width();
    assert!(mean(&upright.left, w - 40..w - 4, 20..100) > 243.0, "left edge {}", mean(&upright.left, w - 40..w - 4, 20..100));
    assert!(mean(&upright.right, 4..40, 20..100) > 243.0, "right edge {}", mean(&upright.right, 4..40, 20..100));
    // Sideways and upside-down scans come out the same.
    for (x, y) in [(rotate90(&a), rotate270(&b)), (rotate180(&a), b.clone()), (rotate270(&a), rotate90(&b))] {
        let o = book_pages(&[x, y], &opt()).unwrap();
        assert!((o.left.width() as i32 - upright.left.width() as i32).abs() <= 2);
        assert!((mean(&o.left, 0..80, 0..600) - mean(&upright.left, 0..80, 0..600)).abs() < 1.5);
        assert!((mean(&o.left, 90..400, 115..131) - mean(&upright.left, 90..400, 115..131)).abs() < 4.0, "turned the wrong way");
    }
}

#[test]
fn glare_on_a_picture_page_is_removed() {
    let page = flat(true);
    let (a, b) = (scanned(&page, true), scanned(&page, false));
    let two = book_pages(&[a, rotate180(&b)], &opt()).unwrap();
    let one = book_pages(&[b], &opt()).unwrap();
    let crop = (4.4 / 25.4 * DPI) as u32;
    let band = 80 - crop..100 - crop;
    let truth = mean(&page, FOLD as u32 + 74..FOLD as u32 + 90, 200..1000);
    let (got, glared) = (mean(&two.right, band.clone(), 200..1000), mean(&one.right, band, 200..1000));
    assert!((got - truth).abs() < 9.0, "expected about {truth}, got {got}");
    assert!(glared > truth + 30.0, "one scan should still show glare: {glared}");
}

#[test]
fn a_page_without_a_fold_is_refused() {
    let blank = RgbImage::from_pixel(W, H, Rgb([250, 250, 250]));
    let e = book_pages(&[blank], &opt()).err().expect("should fail").to_string();
    assert!(e.contains("fold"), "{e}");
    assert!(book_pages(&[], &opt()).is_err());
}

#[test]
fn pdf_has_both_pages() {
    let p = RgbImage::from_pixel(300, 600, Rgb([200, 0, 0]));
    let mut out = Vec::new();
    flatterscan::write_pdf(&[&p, &p], 300.0, 90, &mut out).unwrap();
    let s = String::from_utf8_lossy(&out);
    assert!(s.starts_with("%PDF") && s.contains("/Count 2") && s.contains("/MediaBox [0 0 72.00 144.00]"));
}

#[test]
fn spreads_are_told_from_ordinary_pages() {
    let (text, mixed) = (flat(false), flat(true));
    let (a, b) = (scanned(&text, true), scanned(&text, false));
    let d = Some(DPI);
    for s in [&a, &rotate180(&b), &rotate90(&a), &scanned(&mixed, true)] {
        assert!(is_spread(s, d));
    }
    // The same print lying flat, with no fold: a poster or a two-column page.
    assert!(!is_spread(&text, d));
    assert!(!is_spread(&RgbImage::from_pixel(W, H, Rgb([250, 250, 250])), d));
    assert!(same_spread(&a, &rotate180(&b), d));
    assert!(!same_spread(&a, &scanned(&other_text(), true), d));
    let p = book_pages(&[scanned(&mixed, true), rotate180(&scanned(&mixed, false))], &opt()).unwrap();
    assert!(!is_picture(&p.left, d) && is_picture(&p.right, d));
}

/// The same layout with different words: lines moved about.
fn other_text() -> RgbImage {
    let f = flat(false);
    RgbImage::from_fn(W, H, |x, y| {
        let line = y.saturating_sub(105) / 28;
        let x2 = if x < 800 { (x + 97 * (line * 5 % 7 + 1)) % 800 } else { x };
        let y2 = if (105..H - 120).contains(&y) { 105 + ((line * 11 + 3) % 36) * 28 + (y - 105) % 28 } else { y };
        *f.get_pixel(x2, y2.min(H - 1))
    })
}

#[test]
fn single_pages_are_put_upright() {
    let page = flat(false);
    for turned in [page.clone(), rotate90(&page), rotate180(&page), rotate270(&page)] {
        assert!(upright(&turned, Some(DPI)) == page);
    }
    let blank = RgbImage::from_pixel(400, 300, Rgb([250, 250, 250]));
    assert_eq!(upright(&blank, Some(DPI)).dimensions(), (400, 300));
}

#[test]
fn text_edges_are_not_a_fold() {
    // Two columns side by side on a flat sheet, as in a brochure.
    assert!(!has_fold(&flat(false), Some(DPI)));
    for right in [false, true] {
        let s = scanned(&flat(right), true);
        assert!(has_fold(&s, Some(DPI)));
        assert!(has_fold(&rotate90(&s), Some(DPI)));
    }
    // One page and a strip of the facing one.
    let part = image::imageops::crop_imm(&scanned(&flat(false), true), 0, 0, 1100, H).to_image();
    assert!(has_fold(&part, Some(DPI)));
}
