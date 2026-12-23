//! A made-up poster, scanned in made-up pieces.
use flatterscan::image::{imageops, Rgb, RgbImage};
use flatterscan::{stitch, StitchOptions};

const DPI: f32 = 150.0;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 24) as u32
    }
}

/// Blobs of colour all over, so everything has something to match.
fn poster(w: u32, h: u32, seed: u64) -> RgbImage {
    let mut r = Rng(seed);
    let mut img = RgbImage::from_fn(w, h, |x, y| Rgb([(90 + x * 60 / w) as u8, 110, (150 - y * 60 / h) as u8]));
    for _ in 0..w * h / 900 {
        let (x, y, bw, bh) = (r.next() % w, r.next() % h, 4 + r.next() % 26, 4 + r.next() % 26);
        let c = Rgb([(r.next() % 200) as u8, (r.next() % 200) as u8, (r.next() % 200) as u8]);
        for yy in y..(y + bh).min(h) {
            for xx in x..(x + bw).min(w) {
                img.put_pixel(xx, yy, c);
            }
        }
    }
    img
}

/// One piece: its middle on the poster, how it lay, and how bright this scan came out.
fn piece(p: &RgbImage, mid: (f32, f32), deg: f32, light: f32) -> RgbImage {
    let (s, c) = deg.to_radians().sin_cos();
    let (w, h) = (900u32, 1100u32);
    RgbImage::from_fn(w, h, |x, y| {
        let (dx, dy) = (x as f32 - w as f32 / 2.0, y as f32 - h as f32 / 2.0);
        let (px, py) = (mid.0 + c * dx - s * dy, mid.1 + s * dx + c * dy);
        if px < 0.0 || py < 0.0 || px > p.width() as f32 - 1.01 || py > p.height() as f32 - 1.01 {
            return Rgb([255; 3]);
        }
        let (x0, y0) = (px as u32, py as u32);
        let (fx, fy) = (px.fract(), py.fract());
        let at = |i, j, k| p.get_pixel(x0 + i, y0 + j)[k] as f32;
        Rgb([0, 1, 2].map(|k| {
            let v = (at(0, 0, k) * (1.0 - fx) + at(1, 0, k) * fx) * (1.0 - fy) + (at(0, 1, k) * (1.0 - fx) + at(1, 1, k) * fx) * fy;
            (v * light).min(255.0) as u8
        }))
    })
}

fn opt() -> StitchOptions {
    StitchOptions { dpi: Some(DPI), turns: Some(0), ..Default::default() }
}

/// Average difference from the poster, ignoring the rim.
fn off(got: &RgbImage, want: &RgbImage) -> f32 {
    let (dw, dh) = (got.width() as i32 - want.width() as i32, got.height() as i32 - want.height() as i32);
    assert!(dw.abs() < 14 && dh.abs() < 14, "came out {:?}, should be {:?}", got.dimensions(), want.dimensions());
    // The best of a few small shifts: a trimmed hair at the edge is no error.
    let blur = |i: &RgbImage| imageops::blur(i, 2.0);
    let (g, w) = (blur(got), blur(want));
    let mut best = f32::MAX;
    for sx in -8i32..=8 {
        for sy in -8i32..=8 {
            let (mut s, mut n) = (0.0, 0.0);
            for y in (30..want.height() as i32 - 30).step_by(17) {
                for x in (30..want.width() as i32 - 30).step_by(17) {
                    if let Some(p) = g.get_pixel_checked((x + sx) as u32, (y + sy) as u32) {
                        s += (p[1] as f32 - w.get_pixel(x as u32, y as u32)[1] as f32).abs();
                        n += 1.0;
                    }
                }
            }
            best = best.min(s / n);
        }
    }
    best
}

#[test]
fn six_pieces_shuffled_turned_and_uneven() {
    let p = poster(1900, 1900, 5);
    let all = [
        piece(&p, (430.0, 530.0), 0.0, 1.0),
        piece(&p, (1450.0, 1370.0), 180.8, 0.97),
        piece(&p, (960.0, 530.0), -1.5, 1.04),
        piece(&p, (440.0, 1380.0), 179.0, 1.02),
        piece(&p, (1460.0, 530.0), 1.2, 0.96),
        piece(&p, (950.0, 1370.0), 0.6, 1.0),
    ];
    let s = stitch(&all, &opt()).unwrap();
    assert!(s.left_out.is_empty() && s.notes.is_empty(), "{:?} {:?}", s.left_out, s.notes);
    assert!(s.error_mm < 0.12, "{} mm", s.error_mm);
    assert!(off(&s.image, &p) < 5.0, "{}", off(&s.image, &p));
}

#[test]
fn a_strip_with_a_sideways_piece() {
    let p = poster(1890, 850, 9);
    let s = stitch(&[piece(&p, (440.0, 420.0), 0.0, 1.0), piece(&p, (1450.0, 420.0), 0.7, 1.0), piece(&p, (980.0, 420.0), 90.4, 1.0)], &opt()).unwrap();
    assert!(off(&s.image, &p) < 5.0, "{}", off(&s.image, &p));
}

#[test]
fn a_stranger_is_left_out_and_a_gap_is_reported() {
    let (p, other) = (poster(1500, 1900, 21), poster(1200, 1200, 77));
    // The lower right corner is never scanned.
    let s = stitch(&[piece(&p, (440.0, 540.0), 0.0, 1.0), piece(&other, (600.0, 600.0), 0.0, 1.0), piece(&p, (1060.0, 540.0), 0.0, 1.0), piece(&p, (440.0, 1360.0), 0.0, 1.0)], &opt()).unwrap();
    assert_eq!(s.left_out, [1]);
    assert!(s.notes.iter().any(|n| n.contains("lower right corner")), "{:?}", s.notes);
}

#[test]
fn nothing_in_common_is_an_error() {
    let e = stitch(&[poster(900, 1100, 1), poster(900, 1100, 2)], &opt()).err().expect("should fail").to_string();
    assert!(e.contains("overlap"), "{e}");
    assert!(stitch(&[poster(900, 1100, 1)], &opt()).is_err());
}

#[test]
fn lid_past_the_paper_is_cut_away() {
    // White paper with print; up to 2 mm of its bare margin may go too.
    let mut p = RgbImage::from_pixel(1000, 1700, Rgb([250; 3]));
    let ink = poster(700, 1400, 33);
    imageops::replace(&mut p, &ink, 150, 150);
    let scan = |mid: (f32, f32), deg: f32| {
        let mut s = piece(&p, mid, deg, 1.0);
        let (sn, c) = deg.to_radians().sin_cos();
        for (x, y, q) in s.enumerate_pixels_mut() {
            let (dx, dy) = (x as f32 - 450.0, y as f32 - 550.0);
            let px = mid.0 + c * dx - sn * dy;
            let out = (-px).max(px - 999.0);
            if out > 0.0 {
                // The lid, in shadow near the paper.
                *q = Rgb([(195.0 + 35.0 * (out / 300.0).min(1.0)) as u8; 3]);
            }
        }
        s
    };
    // Lying across: each scan runs past a different side of the paper.
    let s = stitch(&[scan((430.0, 455.0), 90.3), scan((580.0, 1245.0), -90.0)], &opt()).unwrap();
    let turned = imageops::rotate270(&s.image);
    let (w, h) = turned.dimensions();
    assert!((976..1010).contains(&w) && (1676..1710).contains(&h), "{w} x {h}");
    assert!(s.notes.is_empty(), "{:?}", s.notes);
}
