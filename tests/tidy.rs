//! Made-up pages: rows of letter-like marks.
use flatterscan::{cut_page, text_tilt, text_turns, whiten, PageBox};
use image::{imageops, Rgb, RgbImage};

/// Lines of "text": x-height marks, some with tops, now and then a tail.
fn page(paper: [u8; 3]) -> RgbImage {
    let mut p = RgbImage::from_pixel(1275, 1650, Rgb(paper));
    let mut n = 7u32;
    for line in 0..38 {
        let base = 160 + line * 36;
        let mut x = 120;
        while x < 1130 {
            n = n.wrapping_mul(1103515245).wrapping_add(12345);
            let k = n >> 16 & 7;
            let (top, bottom) = if k < 3 { (base - 20, base) } else if k == 3 { (base - 13, base + 6) } else { (base - 13, base) };
            for y in top..bottom {
                for xx in x..x + 8 {
                    p.put_pixel(xx, y, Rgb([30, 30, 34]));
                }
            }
            x += if k == 5 { 26 } else { 12 };
        }
    }
    p
}

fn tilted(p: &RgbImage, deg: f64) -> RgbImage {
    let b = PageBox { x: p.width() as f64 / 2.0, y: p.height() as f64 / 2.0, w: p.width() as f64, h: p.height() as f64, angle: deg.to_radians() };
    cut_page(p, &b)
}

#[test]
fn turns() {
    let p = page([250, 250, 250]);
    assert_eq!(text_turns(&p, 150.0), Some(0));
    assert_eq!(text_turns(&imageops::rotate90(&p), 150.0), Some(3));
    assert_eq!(text_turns(&imageops::rotate180(&p), 150.0), Some(2));
    assert_eq!(text_turns(&RgbImage::from_pixel(900, 900, Rgb([200, 180, 160])), 150.0), None);
}

#[test]
fn tilt() {
    let p = page([250, 250, 250]);
    for deg in [-4.0, -0.7, 0.0, 1.3, 5.0] {
        // Cutting along a box tilted one way leaves the text tilted the other.
        let t = tilted(&p, deg);
        for img in [t.clone(), imageops::rotate90(&t)] {
            let got = text_tilt(&img, 150.0).expect("lines").to_degrees();
            assert!((got + deg).abs() < 0.1, "{deg}: {got}");
        }
    }
    assert_eq!(text_tilt(&RgbImage::from_pixel(900, 900, Rgb([200, 180, 160])), 150.0), None);
}

#[test]
fn white_paper() {
    let mut p = page([236, 222, 190]);
    // Something showing through from the back.
    for y in 1560..1600 {
        for x in 200..600 {
            p.put_pixel(x, y, Rgb([214, 201, 171]));
        }
    }
    let w = whiten(&p, 150.0, 0.5);
    assert_eq!(w.get_pixel(20, 20).0, [255; 3]);
    assert_eq!(w.get_pixel(400, 1580).0, [255; 3]);
    assert!(w.get_pixel(122, 155).0.iter().all(|v| *v < 60));
    // Gently, the show-through stays visible.
    assert!(whiten(&p, 150.0, 0.0).get_pixel(400, 1580).0[1] < 250);
}

#[test]
fn page_with_the_lid_open() {
    let mut p = page([250, 250, 250]);
    assert!(flatterscan::paper_in_dark(&p, 150.0).is_none());
    for (_, y, q) in p.enumerate_pixels_mut() {
        if y >= 1300 {
            *q = Rgb([120 + (y % 7) as u8, 124, 126]);
        }
    }
    let b = flatterscan::paper_in_dark(&p, 150.0).unwrap();
    let c = b.corners();
    assert!(c[0].1 == 0.0 && (1285.0..1301.0).contains(&c[2].1) && c[0].0 == 0.0, "{b:?}");
}
