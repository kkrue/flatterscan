//! Which way up is a scan? Letters in a line share a baseline far more often
//! than they share a top (b, d, h and capitals stick up; few letters hang down).
use crate::raster::Gray;
use image::RgbImage;

struct Blob {
    x0: isize,
    y0: isize,
    x1: isize,
    y1: isize,
}

/// Clockwise quarter turns (0..=3) that put the text upright, and how many
/// more votes the winner had than the runner-up.
pub fn quarter_turns(img: &RgbImage, dpi: f32) -> (u8, usize) {
    let g = Gray::shrunk(img, (dpi / 150.0).max(1.0));
    let blobs = letters(&g);
    let (cw, ch) = (g.w / 40 + 1, g.h / 40 + 1);
    let mut cells = vec![Vec::new(); cw * ch];
    for (i, b) in blobs.iter().enumerate() {
        cells[(b.y0 as usize / 40) * cw + b.x0 as usize / 40].push(i);
    }
    let mut votes = [0usize; 4];
    for a in &blobs {
        let (cx, cy) = (a.x0 as usize / 40, a.y0 as usize / 40);
        let (mut right, mut below): (Option<(isize, &Blob)>, Option<(isize, &Blob)>) = (None, None);
        for yy in cy.saturating_sub(1)..(cy + 3).min(ch) {
            for xx in cx.saturating_sub(1)..(cx + 3).min(cw) {
                for &j in &cells[yy * cw + xx] {
                    let b = &blobs[j];
                    let size = (a.x1 - a.x0).max(a.y1 - a.y0);
                    let ov = a.y1.min(b.y1) - a.y0.max(b.y0);
                    let gap = b.x0 - a.x1;
                    if gap >= 0 && gap < size * 6 / 10 && ov * 2 > (a.y1 - a.y0).min(b.y1 - b.y0) && right.as_ref().is_none_or(|r| gap < r.0) {
                        right = Some((gap, b));
                    }
                    let ov = a.x1.min(b.x1) - a.x0.max(b.x0);
                    let gap = b.y0 - a.y1;
                    if gap >= 0 && gap < size * 6 / 10 && ov * 2 > (a.x1 - a.x0).min(b.x1 - b.x0) && below.as_ref().is_none_or(|r| gap < r.0) {
                        below = Some((gap, b));
                    }
                }
            }
        }
        // Only pairs of different height say anything about up and down.
        if let Some((_, b)) = right {
            let (top, bottom) = ((a.y0 - b.y0).abs(), (a.y1 - b.y1).abs());
            if bottom <= 1 && top > 2 {
                votes[0] += 1;
            }
            if top <= 1 && bottom > 2 {
                votes[2] += 1;
            }
        }
        if let Some((_, b)) = below {
            let (left, right) = ((a.x0 - b.x0).abs(), (a.x1 - b.x1).abs());
            if right <= 1 && left > 2 {
                votes[1] += 1;
            }
            if left <= 1 && right > 2 {
                votes[3] += 1;
            }
        }
    }
    let best = (0..4).max_by_key(|&i| votes[i]).unwrap_or(0);
    let second = (0..4).filter(|&i| i != best).map(|i| votes[i]).max().unwrap_or(0);
    (best as u8, votes[best] - second)
}

/// Letter-sized dark blobs.
fn letters(g: &Gray) -> Vec<Blob> {
    let bg = g.box_blur(15);
    let mut ink: Vec<bool> = g.px.iter().zip(&bg.px).map(|(p, b)| *p < b - 30.0 && *b > 150.0).collect();
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for s in 0..ink.len() {
        if !ink[s] {
            continue;
        }
        ink[s] = false;
        stack.push(s);
        let (x, y) = ((s % g.w) as isize, (s / g.w) as isize);
        let mut b = Blob { x0: x, y0: y, x1: x + 1, y1: y + 1 };
        while let Some(i) = stack.pop() {
            let (x, y) = ((i % g.w) as isize, (i / g.w) as isize);
            b.x0 = b.x0.min(x);
            b.x1 = b.x1.max(x + 1);
            b.y0 = b.y0.min(y);
            b.y1 = b.y1.max(y + 1);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < g.w as isize && ny < g.h as isize {
                    let n = ny as usize * g.w + nx as usize;
                    if ink[n] {
                        ink[n] = false;
                        stack.push(n);
                    }
                }
            }
        }
        let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
        if w.max(h) >= 7 && w.max(h) <= 40 && w.min(h) >= 3 {
            out.push(b);
        }
    }
    out
}

pub fn turned(img: &RgbImage, turns: u8) -> RgbImage {
    use image::imageops::*;
    match turns % 4 {
        1 => rotate90(img),
        2 => rotate180(img),
        3 => rotate270(img),
        _ => img.clone(),
    }
}
