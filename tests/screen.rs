//! A made-up picture, printed in dots four inks deep and scanned.
use flatterscan::{descreen, screen_ruling};
use image::{Rgb, RgbImage};

fn picture(x: f32, y: f32) -> [f32; 3] {
    let r = ((x - 2.0).powi(2) + (y - 1.7).powi(2)).sqrt();
    let edge = if r < 1.1 { 0.25 } else { 0.0 };
    [0.45 + 0.25 * (x * 1.3).sin() + edge, 0.5 + 0.2 * (y * 1.7).cos() - edge, 0.35 + 0.1 * x]
}

/// `lpi` 0 = a photographic print, no dots.
fn scan(dpi: f32, lpi: f32) -> RgbImage {
    let (w, h) = ((4.0 * dpi) as u32, (3.4 * dpi) as u32);
    let ink = |x: f32, y: f32, c: usize, deep: f32| -> f32 {
        if lpi == 0.0 {
            return deep;
        }
        let a = [15f32, 75.0, 0.0][c].to_radians();
        let (u, v) = ((x * a.cos() + y * a.sin()) * lpi, (y * a.cos() - x * a.sin()) * lpi);
        let t = 0.5 + 0.25 * ((std::f32::consts::TAU * u).cos() + (std::f32::consts::TAU * v).cos());
        if t < deep { 1.0 } else { 0.0 }
    };
    RgbImage::from_fn(w, h, |px, py| {
        let mut out = [0.0f32; 3];
        for s in 0..16 {
            let (x, y) = ((px as f32 + (s % 4) as f32 / 4.0) / dpi, (py as f32 + (s / 4) as f32 / 4.0) / dpi);
            let p = picture(x, y);
            for c in 0..3 {
                out[c] += (1.0 - 0.85 * ink(x, y, c, 1.0 - p[c])) / 16.0;
            }
        }
        let k = (px.wrapping_mul(374761393) ^ py.wrapping_mul(668265263)).wrapping_mul(1274126177);
        let n = ((k ^ k >> 15) % 13) as f32 - 6.0;
        Rgb(out.map(|v| (v * 255.0 + n * 0.5).clamp(0.0, 255.0) as u8))
    })
}

/// How rough a smooth patch is.
fn rough(i: &RgbImage, dpi: f32) -> f32 {
    let (x0, y0) = ((3.4 * dpi) as u32, (0.4 * dpi) as u32);
    let v: Vec<f32> = (0..1600).map(|k| i.get_pixel(x0 + k % 40, y0 + k / 40)[1] as f32).collect();
    let m = v.iter().sum::<f32>() / 1600.0;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / 1600.0).sqrt()
}

#[test]
fn dots_go() {
    for (dpi, lpi) in [(600.0, 150.0), (600.0, 133.0), (300.0, 85.0), (1200.0, 175.0)] {
        let s = scan(dpi, lpi);
        let got = screen_ruling(&s, dpi).unwrap_or_else(|| panic!("{lpi} lpi at {dpi} not found"));
        assert!((got / lpi - 1.0).abs() < 0.06, "{lpi} at {dpi}: {got}");
        let d = descreen(&s, dpi).unwrap();
        let (a, b) = (rough(&s, dpi), rough(&d, dpi));
        assert!(b < a * 0.2, "{lpi} at {dpi}: {a} to {b}");
    }
}

#[test]
fn photos_are_left_alone() {
    assert_eq!(screen_ruling(&scan(600.0, 0.0), 600.0), None);
    assert!(descreen(&scan(300.0, 0.0), 300.0).is_none());
}
