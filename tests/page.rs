//! Made-up sheets of paper on made-up glass.
use flatterscan::image::{Rgb, RgbImage};
use flatterscan::{cut_page, find_page, split_photos, PageBox, SplitOptions};

const DPI: f64 = 300.0;
fn mm(v: f64) -> f64 {
    v / 25.4 * DPI
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f64 / u32::MAX as f64
    }
}

/// A letter-size glass with one sheet on it: `paper` colour, printed lines, a
/// shadow along the right and bottom, a little noise and dust.
fn glass(b: &PageBox, paper: [f64; 3], shadow: f64, text: bool) -> RgbImage {
    let mut r = Rng(7);
    let mut img = RgbImage::from_fn(2550, 3300, |x, y| {
        let (u, v) = b.within(x as f64, y as f64);
        let (a, c) = (b.w / 2.0, b.h / 2.0);
        let inside = u.abs() < a && v.abs() < c;
        let mut p = if inside { paper } else { [255.0; 3] };
        if inside && text {
            // Rows of "letters" with 12 mm margins.
            let (tx, ty) = (u + a, v + c);
            if tx > mm(12.0) && tx < b.w - mm(12.0) && ty > mm(12.0) && ty < b.h - mm(12.0) && ty % mm(7.0) < mm(2.6) && tx % mm(2.4) < mm(0.5) {
                p = [50.0; 3];
            }
        }
        if !inside {
            let d = (u - a).max(v - c);
            if d >= 0.0 && d < mm(0.7) && u > -a && v > -c {
                p = [255.0 - shadow * (1.0 - d / mm(0.7)); 3];
            }
        }
        let n = (r.next() - 0.5) * 3.0;
        Rgb(p.map(|c| (c + n).clamp(0.0, 255.0) as u8))
    });
    for _ in 0..60 {
        let (x, y) = ((r.next() * 2540.0) as u32, (r.next() * 3290.0) as u32);
        for i in 0..6 {
            for j in 0..6 {
                img.put_pixel(x + i, y + j, Rgb([225; 3]));
            }
        }
    }
    img
}

fn at(x: f64, y: f64, w: f64, h: f64, deg: f64) -> PageBox {
    PageBox { x: mm(x + w / 2.0), y: mm(y + h / 2.0), w: mm(w), h: mm(h), angle: deg.to_radians() }
}

/// Every side within `tol` mm (sides hanging off the glass can't be seen).
fn close(found: Option<PageBox>, want: &PageBox, tol: f64) {
    let f = found.expect("no page found");
    for (a, b) in f.corners().iter().zip(want.corners()) {
        let (bx, by) = (b.0.clamp(0.0, 2550.0), b.1.clamp(0.0, 3300.0));
        let (ax, ay) = (a.0.clamp(0.0, 2550.0), a.1.clamp(0.0, 3300.0));
        assert!((ax - bx).abs() < mm(tol) && (ay - by).abs() < mm(tol), "corner at {:.1},{:.1} mm, should be {:.1},{:.1}", ax / mm(1.0), ay / mm(1.0), bx / mm(1.0), by / mm(1.0));
    }
}

#[test]
fn yellow_receipt() {
    for (x, y, deg) in [(0.0, 0.0, 0.0), (30.0, 40.0, 0.0), (25.0, 30.0, 3.0), (30.0, 25.0, -7.0)] {
        let b = at(x, y, 137.0, 210.0, deg);
        close(find_page(&glass(&b, [252.0, 252.0, 175.0], 60.0, true), Some(300.0)), &b, 0.8);
    }
}

#[test]
fn off_white_paper() {
    let b = at(20.0, 30.0, 105.0, 148.0, 1.5);
    close(find_page(&glass(&b, [246.0, 245.0, 240.0], 30.0, true), Some(300.0)), &b, 0.8);
}

/// Only the shadow gives it away.
#[test]
fn white_on_white() {
    for (deg, shadow) in [(0.0, 40.0), (0.0, 18.0), (1.5, 40.0), (-2.0, 30.0)] {
        let b = at(8.0, 9.0, 140.0, 200.0, deg);
        let f = find_page(&glass(&b, [255.0; 3], shadow, true), Some(300.0)).unwrap_or_else(|| panic!("nothing found at {deg} degrees, shadow {shadow}"));
        // The right and bottom cast it; the others may stay at the end of the glass.
        let (r, w) = (f.corners()[2], b.corners()[2]);
        assert!((r.0 - w.0).abs() < mm(1.2) && (r.1 - w.1).abs() < mm(1.2), "{deg} {shadow}: {:.1},{:.1} should be {:.1},{:.1}", r.0 / mm(1.0), r.1 / mm(1.0), w.0 / mm(1.0), w.1 / mm(1.0));
        assert!((f.angle - b.angle).to_degrees().abs() < 0.35, "tilt {}", f.angle.to_degrees());
    }
}

/// No visible edge, or a sheet that fills the glass: leave it whole.
#[test]
fn unsure_means_whole() {
    let b = at(0.0, 0.0, 140.0, 200.0, 0.0);
    assert_eq!(find_page(&glass(&b, [255.0; 3], 0.0, true), Some(300.0)), None);
    let full = at(-1.0, -1.0, 218.0, 282.0, 0.0);
    assert_eq!(find_page(&glass(&full, [250.0, 249.0, 240.0], 0.0, true), Some(300.0)), None);
    assert_eq!(find_page(&RgbImage::from_pixel(2550, 3300, Rgb([255; 3])), Some(300.0)), None);
}

/// White page, its edges invisible, with a dark photo and some text: the photo
/// is not the page.
#[test]
fn never_cuts_writing() {
    let sheet = at(0.0, 0.0, 215.0, 279.0, 0.0);
    let mut img = glass(&sheet, [255.0; 3], 0.0, true);
    for y in 600..1500 {
        for x in 500..1700 {
            img.put_pixel(x, y, Rgb([90, 110, 70]));
        }
    }
    assert_eq!(find_page(&img, Some(300.0)), None);
    // A yellow slip with a stray handwritten word beside it.
    let slip = at(10.0, 10.0, 100.0, 120.0, 0.0);
    let mut img = glass(&slip, [252.0, 252.0, 175.0], 40.0, true);
    // Lint on the glass is no reason to stop (a receipt, Dec 2026).
    (0..18).for_each(|i| (0..2).for_each(|j| img.put_pixel(2000 + i, 2000 + j, Rgb([215; 3]))));
    close(find_page(&img, Some(300.0)), &slip, 0.8);
    // Small, pale writing isn't lint.
    let mut faint = img.clone();
    (0..36).for_each(|i| (0..4).for_each(|j| faint.put_pixel(1900 + j, 2300 + i, Rgb([190; 3]))));
    assert_eq!(find_page(&faint, Some(300.0)), None);
    for i in 0..90 {
        for j in 0..5 {
            img.put_pixel(1800 + i, 2400 + (i / 2) % 30 + j, Rgb([80; 3]));
        }
    }
    assert_eq!(find_page(&img, Some(300.0)), None);
}

#[test]
fn cuts_straight() {
    let b = at(25.0, 30.0, 137.0, 180.0, 4.0);
    let img = glass(&b, [252.0, 252.0, 175.0], 40.0, true);
    let out = cut_page(&img, &find_page(&img, Some(300.0)).unwrap());
    assert!((out.width() as f64 - b.w).abs() < mm(1.0) && (out.height() as f64 - b.h).abs() < mm(1.0));
    // Paper into every corner, a hair in from the edge.
    let e = mm(1.0) as u32;
    for (x, y) in [(e, e), (out.width() - e, e), (e, out.height() - e), (out.width() - e, out.height() - e)] {
        assert!(out.get_pixel(x, y)[2] < 200, "corner {x},{y} isn't paper");
    }
    // A level box is copied exactly.
    let flat = PageBox { x: 1000.0, y: 900.0, w: 400.0, h: 300.0, angle: 0.0 };
    let c = cut_page(&img, &flat);
    assert_eq!((c.width(), c.height(), *c.get_pixel(7, 9)), (400, 300, *img.get_pixel(807, 759)));
}

/// An Epson V300's lid: gray toward the left end of the glass, blotchy, dusty (Dec 2026).
fn epson(prints: &[(&PageBox, [f64; 3])]) -> RgbImage {
    let mut r = Rng(11);
    let mut img = RgbImage::from_fn(2550, 3504, |x, y| {
        let (x, y) = (x as f64, y as f64);
        let mut p = [253.0 - 30.0 * (-x / mm(6.0)).exp() - 9.0 * (-(3504.0 - y) / mm(12.0)).exp() + 2.5 * (x / 400.0).sin() * (y / 500.0).cos(); 3];
        for (b, c) in prints {
            let (u, v) = b.within(x, y);
            if u.abs() < b.w / 2.0 && v.abs() < b.h / 2.0 {
                p = c.map(|c| c + 25.0 * (u / 60.0).sin() * (v / 45.0).cos());
            }
        }
        let n = (r.next() - 0.5) * 3.0;
        Rgb(p.map(|c| (c + n).clamp(0.0, 255.0) as u8))
    });
    for (x, y) in [(2440, 440), (400, 2900), (1900, 3000)] {
        (0..15).for_each(|i| (0..9).for_each(|j| img.put_pixel(x + i, y + j, Rgb([120; 3]))));
    }
    img
}

#[test]
fn a_photo_on_an_uneven_lid() {
    for b in [at(0.0, 0.0, 148.0, 100.0, 0.0), at(3.0, 60.0, 100.0, 148.0, 1.5), at(60.0, 80.0, 127.0, 89.0, -2.0)] {
        let img = epson(&[(&b, [110.0, 80.0, 60.0])]);
        close(find_page(&img, Some(300.0)), &b, 1.0);
        let got = split_photos(&img, &SplitOptions { dpi: Some(300.0), ..Default::default() });
        assert_eq!(got.len(), 1, "{:?}", got.iter().map(|p| p.image.dimensions()).collect::<Vec<_>>());
    }
    // Two down the left side, joined by the gray.
    let (a, b) = (at(0.0, 5.0, 148.0, 100.0, 0.0), at(1.0, 130.0, 100.0, 148.0, 0.5));
    let got = split_photos(&epson(&[(&a, [110.0, 80.0, 60.0]), (&b, [60.0, 90.0, 130.0])]), &SplitOptions { dpi: Some(300.0), ..Default::default() });
    assert_eq!(got.len(), 2);
    // Writing beside it still keeps the page whole.
    let mut img = epson(&[(&a, [110.0, 80.0, 60.0])]);
    for k in 0..4 {
        (0..20).for_each(|i| (0..5).for_each(|j| img.put_pixel(1200 + k * 40 + j, 2200 + i, Rgb([90; 3]))));
    }
    assert_eq!(find_page(&img, Some(300.0)), None);
    // Nothing on the glass at all.
    assert_eq!(find_page(&epson(&[]), Some(300.0)), None);
}

/// A coarse preview, squeezed hard: smudges around the photo, and one speck of
/// dust that looks bigger than it is.
#[test]
fn a_photo_in_a_coarse_preview() {
    use flatterscan::image::{codecs::jpeg::JpegEncoder, imageops, load_from_memory};
    let photo = at(0.0, 0.0, 101.0, 149.0, 0.0);
    let mut img = glass(&photo, [40.0, 30.0, 35.0], 0.0, false);
    let mut r = Rng(11);
    // Something to see, right up to the edges.
    for y in 0..(photo.h / 60.0) as u32 {
        for x in 0..(photo.w / 90.0) as u32 {
            let c = Rgb([(r.next() * 230.0) as u8, (r.next() * 200.0) as u8, (r.next() * 160.0) as u8]);
            for (v, u) in (0..60).flat_map(|v| (0..90).map(move |u| (v, u))) {
                img.put_pixel(x * 90 + u, y * 60 + v, c);
            }
        }
    }
    let (dx, dy) = (mm(15.0) as u32, mm(270.0) as u32);
    (0..13).flat_map(|v| (0..14).map(move |u| (u, v))).for_each(|(u, v)| img.put_pixel(dx + u, dy + v, Rgb([150; 3])));
    for quality in [15, 30, 50, 70, 90] {
        for (w, h) in [(850, 1100), (843, 1091), (838, 1085)] {
            let mut data = vec![];
            JpegEncoder::new_with_quality(&mut data, quality).encode_image(&imageops::thumbnail(&img, w, h)).unwrap();
            let seen = load_from_memory(&data).unwrap().into_rgb8();
            let k = w as f64 / 2550.0;
            let b = find_page(&seen, Some((k * DPI) as f32)).unwrap_or_else(|| panic!("nothing at quality {quality}, {w} wide"));
            let c = b.corners()[2];
            assert!((c.0 / k - photo.w).abs() < mm(1.5) && (c.1 / k - photo.h).abs() < mm(1.5), "{b:?}");
        }
    }
}
