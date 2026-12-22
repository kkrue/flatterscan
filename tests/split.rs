//! Made-up photos laid on a white lid, with the soft shadow a real print casts.
use image::{Rgb, RgbImage};
use flatterscan::{split_photos, SplitOptions};

const DPI: f32 = 200.0;

struct Print {
    mid: (f32, f32),
    size: (f32, f32),
    tilt: f32,
    border: f32,
    /// Darkest and lightest tone in the picture.
    tones: (f32, f32),
}

fn print(mid: (f32, f32), size: (f32, f32), tilt: f32) -> Print {
    Print { mid, size, tilt, border: 0.0, tones: (15.0, 215.0) }
}

fn glass(prints: &[Print]) -> RgbImage {
    let look = |x: f32, y: f32| -> f32 {
        let mut v: f32 = 255.0;
        for p in prints {
            let (s, c) = p.tilt.to_radians().sin_cos();
            let (dx, dy) = (x - p.mid.0, y - p.mid.1);
            let (u, w) = (c * dx + s * dy, c * dy - s * dx);
            let (a, b) = (p.size.0 / 2.0, p.size.1 / 2.0);
            if u.abs() <= a && w.abs() <= b {
                if a - u.abs() < p.border || b - w.abs() < p.border {
                    return 246.0;
                }
                let k = ((u / 23.0).sin() * (w / 31.0).cos() + 1.0) / 2.0;
                return p.tones.0 + k * (p.tones.1 - p.tones.0);
            }
            // Shadow, mostly to the right and below.
            let out = (u.abs() - a).max(w.abs() - b);
            let reach = if u > a || w > b { 7.0 } else { 2.0 };
            if out < reach {
                v = v.min(195.0 + 60.0 * out / reach);
            }
        }
        v
    };
    let mut img = RgbImage::from_fn(1700, 2200, |x, y| {
        // Four samples a pixel, for realistic edges.
        let v = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)].iter().map(|o| look(x as f32 + o.0, y as f32 + o.1)).sum::<f32>() / 4.0;
        Rgb([v as u8, v as u8, (v * 0.98) as u8])
    });
    // The lid itself must be pure white, plus some dust.
    img.pixels_mut().filter(|p| p[0] == 255).for_each(|p| p[2] = 255);
    for i in 0..200u32 {
        img.put_pixel(i * 7919 % 1700, i * 104_729 % 2200, Rgb([225, 225, 225]));
    }
    img
}

fn check(prints: &[Print]) -> Vec<flatterscan::Photo> {
    let got = split_photos(&glass(prints), &SplitOptions { dpi: Some(DPI), ..Default::default() });
    assert_eq!(got.len(), prints.len(), "wrong number of photos: {:?}", got.iter().map(|p| (p.center, p.image.dimensions())).collect::<Vec<_>>());
    for (g, p) in got.iter().zip(prints) {
        let off = ((g.center.0 - p.mid.0).powi(2) + (g.center.1 - p.mid.1).powi(2)).sqrt();
        assert!(off < 5.0, "photo at {:?} found at {:?}", p.mid, g.center);
        let (w, h) = (g.image.width() as f32, g.image.height() as f32);
        assert!((w - p.size.0).abs() < 9.0 && (h - p.size.1).abs() < 9.0, "size {:?} came out {w} x {h}", p.size);
        assert!((g.straightened + p.tilt).abs() < 0.35, "tilt {} was corrected by {}", p.tilt, g.straightened);
    }
    got
}

#[test]
fn a_full_glass_of_crooked_prints() {
    let got = check(&[
        print((420.0, 340.0), (700.0, 500.0), 2.5),
        print((1240.0, 350.0), (700.0, 500.0), -4.0),
        print((330.0, 1050.0), (500.0, 700.0), 0.0),
        print((900.0, 1060.0), (500.0, 700.0), 7.0),
        print((1440.0, 1000.0), (400.0, 600.0), -1.0),
        print((450.0, 1800.0), (700.0, 500.0), -0.6),
        print((1250.0, 1800.0), (700.0, 500.0), 12.0),
    ]);
    // No lid or shadow left along the edges.
    for g in &got {
        let (w, h) = g.image.dimensions();
        let white = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain((0..h).flat_map(|y| [(0, y), (w - 1, y)])).filter(|&(x, y)| g.image.get_pixel(x, y)[1] > 235).count();
        assert!(white < 12, "{white} white pixels along the edge");
    }
}

#[test]
fn white_borders_stay_on() {
    let mut p = [print((450.0, 400.0), (700.0, 500.0), 3.0), print((1200.0, 1300.0), (600.0, 800.0), -2.0)];
    for border in [14.0, 20.0, 30.0] {
        p.iter_mut().for_each(|p| p.border = border);
        check(&p);
    }
}

#[test]
fn washed_out_prints_are_found_whole() {
    let mut p = [print((500.0, 500.0), (700.0, 500.0), -2.0), print((1200.0, 1500.0), (700.0, 500.0), 1.5)];
    p.iter_mut().for_each(|p| p.tones = (185.0, 253.0));
    check(&p);
}

#[test]
fn close_crooked_neighbours_come_apart() {
    check(&[print((500.0, 400.0), (800.0, 500.0), 9.0), print((1290.0, 520.0), (720.0, 500.0), 9.0), print((700.0, 1050.0), (800.0, 560.0), 0.0)]);
}

#[test]
fn an_empty_glass_has_no_photos() {
    assert!(split_photos(&glass(&[]), &SplitOptions { dpi: Some(DPI), ..Default::default() }).is_empty());
}

#[test]
fn touching_prints_are_reported() {
    let got = split_photos(&glass(&[print((500.0, 500.0), (700.0, 500.0), 0.0), print((760.0, 1050.0), (700.0, 604.0), 0.0)]), &SplitOptions { dpi: Some(DPI), ..Default::default() });
    assert_eq!(got.len(), 1);
    assert!(got[0].note.is_some());
}
