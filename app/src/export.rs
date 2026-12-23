//! Saving: numbered pictures, or one PDF. A scan that isn't cropped, turned or
//! whitened is saved as the very data the scanner sent.

use anyhow::{bail, Context, Result};
use image::codecs::jpeg::{JpegEncoder, PixelDensity};
use image::{DynamicImage, RgbImage};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::scanner::jpeg_info;
use crate::sheet::{self, Sheet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Jpeg,
    Png,
    Pdf,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Jpeg, Format::Png, Format::Pdf];
    pub fn label(self) -> &'static str {
        match self {
            Format::Jpeg => "JPEG pictures",
            Format::Png => "PNG pictures",
            Format::Pdf => "One PDF",
        }
    }
    fn ext(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::Pdf => "pdf",
        }
    }
}

/// The first name from `number` on that isn't taken, and its number.
pub fn next_name(dir: &Path, prefix: &str, number: u32, f: Format) -> (PathBuf, u32) {
    let prefix: String = prefix.trim_start().chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
    let mut n = number;
    loop {
        let p = dir.join(format!("{prefix}{n:03}.{}", f.ext()));
        if !p.exists() {
            return (p, n);
        }
        n += 1;
    }
}

/// Saves them all. Gives the files made and the number to go on with.
pub fn save(waiting: &Path, sheets: &[Sheet], dir: &Path, prefix: &str, mut number: u32, f: Format) -> Result<(Vec<PathBuf>, u32)> {
    if sheets.is_empty() {
        bail!("There's nothing to save.");
    }
    std::fs::create_dir_all(dir).with_context(|| format!("Couldn't use the folder {}", dir.display()))?;
    let mut made = vec![];
    let done = (|| -> Result<()> {
        let mut put = |data: &[u8]| -> Result<()> {
            let (p, n) = next_name(dir, prefix, number, f);
            let mut file = std::fs::File::options().write(true).create_new(true).open(&p).with_context(|| format!("Couldn't save {}", p.display()))?;
            made.push(p.clone());
            file.write_all(data).and_then(|_| file.sync_all()).with_context(|| format!("Couldn't save {}", p.display()))?;
            number = n + 1;
            Ok(())
        };
        if f == Format::Pdf {
            let pages = sheets.iter().map(|s| page_jpeg(&waiting.join(&s.file), s).map(|(d, turn)| (d, turn, s.dpi))).collect::<Result<Vec<_>>>()?;
            return put(&pdf(&pages)?);
        }
        for s in sheets {
            put(&picture(&waiting.join(&s.file), s, f)?)?;
        }
        Ok(())
    })();
    if let Err(e) = done {
        // All or nothing, so trying again doesn't leave doubles.
        made.iter().for_each(|p| drop(std::fs::remove_file(p)));
        return Err(e);
    }
    Ok((made, number))
}

/// Cropped and whitened, in gray if it was scanned in gray.
fn cut(file: &Path, s: &Sheet, turn: u32, mirror: bool) -> Result<DynamicImage> {
    let img = sheet::open(file)?;
    let gray = !img.color().has_color();
    let out = sheet::turned(s.cut(&img.into_rgb8()), turn, mirror);
    Ok(like(out, gray))
}

/// In gray if it came from something gray.
pub fn like(img: RgbImage, gray: bool) -> DynamicImage {
    let img = DynamicImage::ImageRgb8(img);
    if gray { DynamicImage::ImageLuma8(img.into_luma8()) } else { img }
}

pub fn jpeg(img: &DynamicImage, dpi: u32) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut e = JpegEncoder::new_with_quality(&mut out, 93);
    e.set_pixel_density(PixelDensity::dpi(dpi.min(u16::MAX as u32) as u16));
    e.encode_image(img)?;
    Ok(out)
}

/// The scan's own JPEG data, if nothing in the picture itself has to change.
fn untouched(file: &Path, s: &Sheet) -> Result<Option<Vec<u8>>> {
    if s.area.is_some() || s.white || s.mirror || s.smooth {
        return Ok(None);
    }
    let data = std::fs::read(file)?;
    Ok(jpeg_info(&data).is_ok_and(|i| matches!(i.parts, 1 | 3)).then_some(data))
}

/// For a PDF page: the picture, and the turn that's only noted on the page
/// (a mirrored one is turned here, since a page can't note that).
fn page_jpeg(file: &Path, s: &Sheet) -> Result<(Vec<u8>, u32)> {
    if s.mirror {
        return Ok((jpeg(&cut(file, s, s.turn, true)?, s.dpi)?, 0));
    }
    Ok((match untouched(file, s)? {
        Some(d) => d,
        None => jpeg(&cut(file, s, 0, false)?, s.dpi)?,
    }, s.turn))
}

pub fn picture(file: &Path, s: &Sheet, f: Format) -> Result<Vec<u8>> {
    if f == Format::Jpeg {
        if s.turn == 0 {
            if let Some(d) = untouched(file, s)? {
                return Ok(d);
            }
        }
        return jpeg(&cut(file, s, s.turn, s.mirror)?, s.dpi);
    }
    png(&cut(file, s, s.turn, s.mirror)?, s.dpi)
}

pub fn png(img: &DynamicImage, dpi: u32) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut e = png::Encoder::new(&mut out, img.width(), img.height());
    e.set_color(if img.color().has_color() { png::ColorType::Rgb } else { png::ColorType::Grayscale });
    e.set_depth(png::BitDepth::Eight);
    let per_metre = (dpi as f64 / 0.0254).round() as u32;
    e.set_pixel_dims(Some(png::PixelDimensions { xppu: per_metre, yppu: per_metre, unit: png::Unit::Meter }));
    let mut w = e.write_header()?;
    w.write_image_data(img.as_bytes())?;
    w.finish()?;
    Ok(out)
}

/// JPEG pages into a PDF as they are, true size. Each comes with its turn
/// (clockwise) and resolution.
fn pdf(pages: &[(Vec<u8>, u32, u32)]) -> Result<Vec<u8>> {
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut at = vec![];
    let mut obj = |out: &mut Vec<u8>, head: String, stream: Option<&[u8]>| {
        at.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{head}\n", at.len()).as_bytes());
        if let Some(s) = stream {
            out.extend_from_slice(b"stream\n");
            out.extend_from_slice(s);
            out.extend_from_slice(b"\nendstream\n");
        }
        out.extend_from_slice(b"endobj\n");
    };
    // 1 = catalog, 2 = page list, then three for each page: page, picture, drawing.
    let kids: Vec<String> = (0..pages.len()).map(|n| format!("{} 0 R", 3 + n * 3)).collect();
    obj(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into(), None);
    obj(&mut out, format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")), None);
    for (n, (data, turn, dpi)) in pages.iter().enumerate() {
        let j = jpeg_info(data)?;
        let (w, h) = (j.w as f64 * 72.0 / *dpi as f64, j.h as f64 * 72.0 / *dpi as f64);
        let space = if j.parts == 1 { "/DeviceGray" } else { "/DeviceRGB" };
        let id = 3 + n * 3;
        obj(
            &mut out,
            format!("<< /Type /Page /Parent 2 0 R /Rotate {turn} /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>", id + 1, id + 2),
            None,
        );
        obj(
            &mut out,
            format!("<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {space} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>", j.w, j.h, data.len()),
            Some(data),
        );
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /Im0 Do Q");
        obj(&mut out, format!("<< /Length {} >>", draw.len()), Some(draw.as_bytes()));
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1);
    at.iter().for_each(|a| tail.push_str(&format!("{a:010} 00000 n \n")));
    tail.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", at.len() + 1));
    out.extend_from_slice(tail.as_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flatterscan::PageBox;

    #[test]
    fn numbers_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("flatterscan-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (wait, out) = (dir.join("wait"), dir.join("out"));
        std::fs::create_dir_all(&wait).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let img = RgbImage::from_fn(400, 300, |x, _| image::Rgb([if x < 200 { 220 } else { 30 }, 80, 80]));
        let raw = jpeg(&like(img, false), 200).unwrap();
        std::fs::write(wait.join("a.jpg"), &raw).unwrap();
        let a = Sheet { file: "a.jpg".into(), size: (400, 300), dpi: 200, turn: 0, area: None, white: false, level: 0.4, spread: false, mirror: false, smooth: false };
        let b = Sheet { turn: 90, area: Some(PageBox { x: 100.0, y: 100.0, w: 120.0, h: 60.0, angle: 0.0 }), ..a.clone() };
        std::fs::write(out.join("Trip 002.jpg"), b"mine").unwrap();
        let (made, next) = save(&wait, &[a.clone(), b.clone()], &out, "Trip ", 1, Format::Jpeg).unwrap();
        let names: Vec<String> = made.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!((names, next), (vec!["Trip 001.jpg".to_string(), "Trip 003.jpg".to_string()], 4));
        assert_eq!(std::fs::read(out.join("Trip 002.jpg")).unwrap(), b"mine");
        // Untouched is the very same data; the other is cut, turned and keeps its resolution.
        assert_eq!(std::fs::read(&made[0]).unwrap(), raw);
        let i = jpeg_info(&std::fs::read(&made[1]).unwrap()).unwrap();
        assert_eq!((i.w, i.h, i.dpi), (60, 120, 200));
        // PNG and PDF.
        let (made, _) = save(&wait, &[b.clone()], &out, "a/b", 7, Format::Png).unwrap();
        assert!(made[0].ends_with("a-b007.png"));
        assert_eq!(image::open(&made[0]).unwrap().into_rgb8().dimensions(), (60, 120));
        let (made, next) = save(&wait, &[a, b], &out, "x", 9, Format::Pdf).unwrap();
        assert_eq!((made.len(), next), (1, 10));
        // One bad page: nothing is left behind.
        let bad = Sheet { file: "none.jpg".into(), size: (1, 1), dpi: 200, turn: 0, area: None, white: false, level: 0.0, spread: false, mirror: false, smooth: false };
        let good = Sheet { file: "a.jpg".into(), size: (400, 300), ..bad.clone() };
        assert!(save(&wait, &[good, bad], &out, "z", 1, Format::Jpeg).is_err());
        assert!(!out.join("z001.jpg").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
