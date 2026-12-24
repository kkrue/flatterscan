use flatterscan::{find_edges, find_outline, PageBox};
use image::{Rgb, RgbImage};

const MM: f64 = 200.0 / 25.4;

fn noise(x: u32, y: u32) -> f64 {
    let n = (x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)).wrapping_mul(1274126177);
    ((n >> 16) & 255) as f64 / 255.0 - 0.5
}

/// A glass at 200 dpi: `back` behind, and in the box whatever `thing` says for its mm from the middle.
fn glass(back: [f64; 3], b: &PageBox, thing: impl Fn(f64, f64) -> [f64; 3]) -> RgbImage {
    RgbImage::from_fn(1700, 2338, |x, y| {
        let (dx, dy) = (x as f64 + 0.5 - b.x, y as f64 + 0.5 - b.y);
        let (s, c) = b.angle.sin_cos();
        let (u, v) = (dx * c + dy * s, dy * c - dx * s);
        let p = if u.abs() < b.w / 2.0 && v.abs() < b.h / 2.0 { thing(u / MM, v / MM) } else { back };
        Rgb(p.map(|c| (c + 3.0 * noise(x, y)).clamp(0.0, 255.0) as u8))
    })
}

fn at(x: f64, y: f64, w: f64, h: f64, deg: f64) -> PageBox {
    PageBox { x: (x + w / 2.0) * MM, y: (y + h / 2.0) * MM, w: w * MM, h: h * MM, angle: deg.to_radians() }
}

fn picture(u: f64, v: f64) -> [f64; 3] {
    let t = (u / 7.0).sin() * (v / 9.0).cos();
    [120.0 + 70.0 * t, 90.0 + 50.0 * (u / 11.0).cos(), 80.0 + 60.0 * (v / 5.0).sin()]
}

fn close(got: Option<PageBox>, b: &PageBox) {
    let g = got.unwrap_or_else(|| panic!("nothing found, wanted {b:?}"));
    for (p, q) in g.corners().iter().zip(b.corners()) {
        assert!((p.0 - q.0).hypot(p.1 - q.1) < 3.0 * MM, "{g:?} should be {b:?}");
    }
}

#[test]
fn whatever_is_behind() {
    for back in [[4.0; 3], [60.0, 62.0, 66.0], [150.0; 3], [252.0; 3]] {
        for b in [at(30.0, 40.0, 130.0, 180.0, 0.0), at(35.0, 60.0, 150.0, 100.0, 2.0), at(0.0, 0.0, 150.0, 200.0, 0.0)] {
            close(find_outline(&glass(back, &b, picture), Some(200.0)), &b);
        }
    }
}

#[test]
fn a_white_page_with_the_lid_open() {
    // As calm as a lid, but for a few lines of text.
    let page = |u: f64, v: f64| if u.abs() < 50.0 && v.abs() < 70.0 && v.rem_euclid(6.0) < 2.0 && (u * 1.3).sin() > -0.3 { [40.0; 3] } else { [246.0; 3] };
    for back in [[5.0; 3], [70.0; 3]] {
        let b = at(20.0, 25.0, 140.0, 210.0, 0.8);
        close(find_outline(&glass(back, &b, page), Some(200.0)), &b);
    }
}

#[test]
fn leaves_alone_what_it_should() {
    let all = at(-10.0, -10.0, 300.0, 400.0, 0.0);
    // A picture that fills the glass, bare glass, and a page of text on a lid as white as itself.
    let real = |u: f64, v: f64| picture(u, v).map(|c| c + 25.0 * (u * 2.3 + v).sin() * (v * 1.9 - u).cos());
    assert_eq!(find_outline(&glass([0.0; 3], &all, real), Some(200.0)), None);
    assert_eq!(find_outline(&glass([250.0; 3], &all, |_, _| [250.0; 3]), Some(200.0)), None);
    let text = |u: f64, v: f64| {
        let line = (-120.0..100.0).contains(&v) && u.abs() < 75.0 && v.rem_euclid(5.0) < 2.2 && (u * 2.1 + v).sin() > -0.4;
        let title = (-138.0..-132.0).contains(&v) && u.abs() < 40.0 && (u * 1.5).sin() > 0.0;
        if line || title { [50.0; 3] } else { [250.0; 3] }
    };
    assert_eq!(find_outline(&glass([250.0; 3], &all, text), Some(200.0)), None);
}

/// Kurt's rule: it's the lines that count. Dust all over, and a side that fades into the lid for a third of its length.
#[test]
fn broken_lines_and_dust() {
    for back in [[60.0, 62.0, 66.0], [200.0; 3], [250.0; 3]] {
        let b = at(30.0, 40.0, 130.0, 180.0, 1.0);
        let fading = |u: f64, v: f64| {
            let k = if v > 30.0 { ((65.0 - u) / 25.0).clamp(0.0, 1.0) } else { 1.0 };
            let p = picture(u, v);
            std::array::from_fn(|i| p[i] * k + back[i] * (1.0 - k))
        };
        let mut img = glass(back, &b, fading);
        for i in 0..60u32 {
            let (x, y) = (i * 7919 % 1690, i * 6101 % 2330);
            for (dx, dy) in (0..8).flat_map(|v| (0..8).map(move |u| (u, v))) {
                img.put_pixel(x + dx, y + dy, flatterscan::image::Rgb([128; 3]));
            }
        }
        close(find_edges(&img, Some(200.0)), &b);
    }
}

/// White on white, only print to be seen: nothing may be cut off.
#[test]
fn a_heading_is_no_edge() {
    let all = at(-10.0, -10.0, 300.0, 400.0, 0.0);
    let page = |u: f64, v: f64| {
        let title = (-120.0..-116.5).contains(&v) && u.abs() < 80.0 && (u * 1.7).rem_euclid(3.0) < 2.0;
        let photo = (-60.0..60.0).contains(&v) && (-70.0..70.0).contains(&u) && (v + 60.0).rem_euclid(40.0) < 34.0;
        if title { [40.0; 3] } else if photo { picture(u, v) } else { [251.0; 3] }
    };
    let img = glass([251.0; 3], &all, page);
    if let Some(b) = find_edges(&img, Some(200.0)) {
        assert!(b.corners()[0].1 < 25.0 * MM, "the title is cut off: {b:?}");
    }
}
