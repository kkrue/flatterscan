//! Printed pictures are made of tiny dots in a regular grid (the screen). A
//! scan sharp enough to see them looks grainy, and shows ripples when it's
//! shrunk. This finds how fine the grid is and smooths just that away.
use crate::raster::Raster;
use image::RgbImage;
use rayon::prelude::*;

const N: usize = 256;

/// Lines per inch of the printing screen. `None` if there's no regular
/// pattern, as on a photographic print, plain text, or a scan too coarse for it.
pub fn screen_ruling(img: &RgbImage, dpi: f32) -> Option<f32> {
    period(img, dpi).map(|p| dpi / p)
}

/// The scan without its printing dots, a little sharpened to make up for it.
/// `None` if it has none.
pub fn descreen(img: &RgbImage, dpi: f32) -> Option<RgbImage> {
    let p = period(img, dpi)?;
    let px = Raster::from_rgb(img);
    // Wide enough to leave under a twentieth of the dots.
    let mut soft = px.blur(0.40 * p);
    let wide = soft.blur(0.75 * p);
    soft.px.par_iter_mut().zip(&wide.px).for_each(|(s, w)| {
        for c in 0..3 {
            s[c] += 0.8 * (s[c] - w[c]);
        }
    });
    Some(soft.to_rgb())
}

/// How far apart the dots are, in pixels.
fn period(img: &RgbImage, dpi: f32) -> Option<f32> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < N || h < N {
        return None;
    }
    let grey = image::imageops::grayscale(img);
    // Dots show best where it's neither paper nor solid ink: look at the busiest such places.
    let (nx, ny) = (w / N, h / N);
    let mut spots: Vec<(usize, usize, usize)> = (0..nx * ny)
        .map(|t| {
            let (x0, y0) = (t % nx * N, t / nx * N);
            let mid = (0..N * N).step_by(7).filter(|i| (40..225).contains(&grey.get_pixel((x0 + i % N) as u32, (y0 + i / N) as u32)[0])).count();
            (mid, x0, y0)
        })
        .collect();
    spots.sort_by(|a, b| b.cmp(a));
    spots.truncate(16);
    let found: Vec<f32> = spots
        .par_iter()
        .filter_map(|&(mid, x0, y0)| {
            // At least a third of the tile has to be picture.
            if mid * 7 < N * N / 3 {
                return None;
            }
            let v: Vec<f32> = (0..N * N).map(|i| grey.get_pixel((x0 + i % N) as u32, (y0 + i / N) as u32)[0] as f32).collect();
            peak(&spectrum(&v), dpi)
        })
        .collect();
    // Several places have to agree.
    let agree = |f: f32| found.iter().filter(|g| (*g / f - 1.0).abs() < 0.06).count();
    let best = found.iter().copied().max_by_key(|f| agree(*f))?;
    (agree(best) >= 3 && agree(best) * 2 >= found.len()).then(|| 1.0 / best)
}

/// The clearest regular pattern in the range printers use, in cycles per pixel.
fn peak(power: &[f32], dpi: f32) -> Option<f32> {
    let half = N as i32 / 2;
    // The usual level at each distance from the middle.
    let mut rings: Vec<Vec<f32>> = vec![vec![]; half as usize + 1];
    let at = |i: usize| ((i % N) as i32, (i / N) as i32);
    let freq = |i: usize| {
        let (x, y) = at(i);
        (if x >= half { x - N as i32 } else { x }, if y >= half { y - N as i32 } else { y })
    };
    for (i, p) in power.iter().enumerate() {
        let (x, y) = freq(i);
        let r = ((x * x + y * y) as f32).sqrt() as usize;
        if r <= half as usize {
            rings[r].push(*p);
        }
    }
    let usual: Vec<f32> = rings.iter_mut().map(|r| crate::raster::percentile(r, 0.5).max(1e-3)).collect();
    let get = |x: i32, y: i32| power[y.rem_euclid(N as i32) as usize * N + x.rem_euclid(N as i32) as usize];
    // A spot by itself. Edges and texture in the picture make streaks and clouds instead.
    let alone = |x: i32, y: i32| {
        let near = (-1..=1).flat_map(|b| (-1..=1).map(move |a| (a, b))).map(|(a, b)| get(x + a, y + b)).fold(0.0, f32::max);
        let round: Vec<f32> = (0..24).map(|k| (k as f32 * std::f32::consts::TAU / 24.0).sin_cos()).map(|(s, c)| get(x + (5.0 * c).round() as i32, y + (5.0 * s).round() as i32)).collect();
        near > 12.0 * round.iter().copied().fold(0.0, f32::max)
    };
    let mut strong: Vec<(f32, f32)> = vec![];
    for (i, p) in power.iter().enumerate() {
        let (x, y) = freq(i);
        let r = ((x * x + y * y) as f32).sqrt();
        let f = r / N as f32;
        // 55 to 220 lines per inch, and coarse enough for the scan to hold.
        if f * dpi < 55.0 || f * dpi > 220.0 || f > 0.46 {
            continue;
        }
        // JPEG blocks repeat every 8 pixels, straight across or down.
        let block = |v: i32| (v.rem_euclid(N as i32 / 8)).min((-v).rem_euclid(N as i32 / 8)) <= 1;
        if (x.abs() <= 1 && block(y)) || (y.abs() <= 1 && block(x)) {
            continue;
        }
        if p / usual[r as usize] < 60.0 || !alone(x, y) {
            continue;
        }
        // A grid repeats both ways: there's a second pattern at a right angle.
        let twin = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx - y, dy + x))).any(|(x, y)| get(x, y) > 15.0 * usual[r as usize] && get(x, y) > 0.02 * p && alone(x, y));
        if twin {
            strong.push((*p, f));
        }
    }
    let top = strong.iter().map(|s| s.0).fold(0.0, f32::max);
    // The coarsest of the strong ones: finer ones are its overtones.
    strong.iter().filter(|s| s.0 > 0.2 * top).map(|s| s.1).min_by(f32::total_cmp)
}

/// Power at every frequency of a square tile.
fn spectrum(v: &[f32]) -> Vec<f32> {
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let fade: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect();
    let mut a: Vec<(f32, f32)> = v.iter().enumerate().map(|(i, p)| ((p - mean) * fade[i % N] * fade[i / N], 0.0)).collect();
    a.chunks_mut(N).for_each(fft);
    let mut col = vec![(0.0, 0.0); N];
    for x in 0..N {
        (0..N).for_each(|y| col[y] = a[y * N + x]);
        fft(&mut col);
        (0..N).for_each(|y| a[y * N + x] = col[y]);
    }
    a.iter().map(|c| c.0 * c.0 + c.1 * c.1).collect()
}

/// In place; the length is a power of two.
fn fft(a: &mut [(f32, f32)]) {
    let n = a.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let turn = -std::f32::consts::TAU / len as f32;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (sn, cs) = (turn * k as f32).sin_cos();
                let (p, q) = (a[s + k], a[s + k + len / 2]);
                let t = (q.0 * cs - q.1 * sn, q.0 * sn + q.1 * cs);
                a[s + k] = (p.0 + t.0, p.1 + t.1);
                a[s + k + len / 2] = (p.0 - t.0, p.1 - t.1);
            }
        }
        len *= 2;
    }
}
