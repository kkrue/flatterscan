//! Float images and the few filters the rest of the library needs.
use image::{GrayImage, RgbImage};
use rayon::prelude::*;

#[derive(Clone)]
pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 3]>,
}

pub fn luma(p: [f32; 3]) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

pub fn cubic(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        -0.5 * t + t2 - 0.5 * t3,
        1.0 - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2.0 * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

impl Raster {
    pub fn from_rgb(i: &RgbImage) -> Self {
        let px = i.pixels().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
        Raster { w: i.width() as usize, h: i.height() as usize, px }
    }

    pub fn to_rgb(&self) -> RgbImage {
        let raw = self.px.iter().flat_map(|p| p.map(|v| v.round().clamp(0.0, 255.0) as u8)).collect();
        RgbImage::from_raw(self.w as u32, self.h as u32, raw).expect("size matches")
    }

    fn clamped(&self, x: isize, y: isize) -> [f32; 3] {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }

    /// Cubic sample along a row.
    pub fn sample_row(&self, x: f32, y: usize) -> [f32; 3] {
        let x0 = x.floor();
        let k = cubic(x - x0);
        let mut o = [0.0; 3];
        for (i, k) in k.iter().enumerate() {
            let p = self.clamped(x0 as isize + i as isize - 1, y as isize);
            (0..3).for_each(|c| o[c] += k * p[c]);
        }
        o
    }

    /// Cubic sample anywhere.
    pub fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let y0 = y.floor();
        let k = cubic(y - y0);
        let mut o = [0.0; 3];
        for (i, k) in k.iter().enumerate() {
            let yy = (y0 as isize + i as isize - 1).clamp(0, self.h as isize - 1) as usize;
            let p = self.sample_row(x, yy);
            (0..3).for_each(|c| o[c] += k * p[c]);
        }
        o
    }

    pub fn blur(&self, sigma: f32) -> Raster {
        let k = kernel(sigma);
        let r = (k.len() / 2) as isize;
        let pass = |src: &Raster, dx: isize, dy: isize| {
            let mut out = src.clone();
            out.px.par_chunks_mut(src.w).enumerate().for_each(|(y, row)| {
                for (x, o) in row.iter_mut().enumerate() {
                    let mut s = [0.0; 3];
                    for (i, k) in k.iter().enumerate() {
                        let d = i as isize - r;
                        let p = src.clamped(x as isize + d * dx, y as isize + d * dy);
                        (0..3).for_each(|c| s[c] += k * p[c]);
                    }
                    *o = s;
                }
            });
            out
        };
        pass(&pass(self, 1, 0), 0, 1)
    }
}

fn kernel(sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil() as isize;
    let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let s: f32 = k.iter().sum();
    k.iter().map(|v| v / s).collect()
}

/// Gaussian blur of a plain list of numbers; the ends repeat.
pub fn smooth(v: &[f32], sigma: f32) -> Vec<f32> {
    let k = kernel(sigma);
    let r = (k.len() / 2) as isize;
    (0..v.len() as isize)
        .map(|i| k.iter().enumerate().map(|(j, k)| k * v[(i + j as isize - r).clamp(0, v.len() as isize - 1) as usize]).sum())
        .collect()
}

/// Grey float image.
#[derive(Clone)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<f32>,
}

impl Gray {
    /// Shrinks by averaging blocks; `f` >= 1 is the factor.
    pub fn shrunk(i: &RgbImage, f: f32) -> Gray {
        Gray::shrunk_gray(&image::imageops::grayscale(i), f)
    }

    pub fn shrunk_gray(g: &GrayImage, f: f32) -> Gray {
        let (w, h) = ((g.width() as f32 / f) as usize, (g.height() as f32 / f) as usize);
        let mut px = vec![0.0; w * h];
        px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let (y0, y1) = ((y as f32 * f) as u32, (((y + 1) as f32 * f) as u32).min(g.height()));
            for (x, o) in row.iter_mut().enumerate() {
                let (x0, x1) = ((x as f32 * f) as u32, (((x + 1) as f32 * f) as u32).min(g.width()));
                let (mut s, mut n) = (0u32, 0u32);
                for yy in y0..y1.max(y0 + 1) {
                    for xx in x0..x1.max(x0 + 1) {
                        s += g.get_pixel(xx, yy)[0] as u32;
                        n += 1;
                    }
                }
                *o = s as f32 / n as f32;
            }
        });
        Gray { w, h, px }
    }

    pub fn at(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }

    /// Box blur with the given radius.
    pub fn box_blur(&self, r: usize) -> Gray {
        let (w, h) = (self.w, self.h);
        let mut sum = vec![0f64; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0f64;
            for x in 0..w {
                row += self.px[y * w + x] as f64;
                sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
            }
        }
        let mut px = vec![0.0; w * h];
        px.par_chunks_mut(w).enumerate().for_each(|(y, o)| {
            let (a, b) = (y.saturating_sub(r), (y + r + 1).min(h));
            for (x, o) in o.iter_mut().enumerate() {
                let (c, d) = (x.saturating_sub(r), (x + r + 1).min(w));
                let s = sum[b * (w + 1) + d] - sum[a * (w + 1) + d] - sum[b * (w + 1) + c] + sum[a * (w + 1) + c];
                *o = (s / ((b - a) * (d - c)) as f64) as f32;
            }
        });
        Gray { w, h, px }
    }
}

/// The value below which `q` (0..1) of the numbers fall. Reorders its input.
pub fn percentile(v: &mut [f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let i = ((v.len() - 1) as f32 * q).round() as usize;
    *v.select_nth_unstable_by(i, |a, b| a.total_cmp(b)).1
}
