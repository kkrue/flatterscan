//! The slow jobs, each on a thread of its own, reporting back to the window.

use anyhow::{Context, Result};
use eframe::egui;
use image::{imageops, ImageDecoder, RgbImage};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use crate::export::{self, Format};
use crate::scanner::{self, Caps, Opts, Scanner};
use crate::sheet::{self, Auto, Sheet};
use crate::store;

/// Longest side of the picture kept for the bottom row, and for the large view.
const SMALL: u32 = 480;
const LARGE: u32 = 2200;

pub enum Msg {
    Scanners(Result<Vec<Scanner>>),
    Ready(Result<Caps>),
    /// A finished scan, its small copy, and which file it takes the place of.
    Scanned(Result<(Sheet, RgbImage)>, Option<String>),
    /// Something worth knowing about the scan that just came.
    Note(String),
    Added(Result<(Sheet, RgbImage)>),
    Small(String, RgbImage),
    Large(String, Result<RgbImage>),
    /// Find Edges: what was found.
    Edges(String, Option<flatterscan::PageBox>),
    Saved(Result<(Vec<PathBuf>, u32)>),
    Folder(PathBuf),
}

pub struct Work {
    ctx: egui::Context,
    tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
}

fn block<T>(f: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(f)
}

fn shrunk(img: &RgbImage, most: u32) -> RgbImage {
    let k = most as f64 / img.width().max(img.height()) as f64;
    if k >= 1.0 {
        return img.clone();
    }
    imageops::thumbnail(img, ((img.width() as f64 * k) as u32).max(1), ((img.height() as f64 * k) as u32).max(1))
}

/// A sheet for a file already in the waiting folder.
fn sheet_for(file: &Path, dpi: u32, auto: Auto, white: bool, level: f32) -> Result<(Sheet, RgbImage)> {
    let img = sheet::open(file)?.into_rgb8();
    let (area, turn) = sheet::look_at(&img, dpi, auto);
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok((Sheet { file: name, size: img.dimensions(), dpi, turn, area, white, level }, shrunk(&img, SMALL)))
}

/// A picture from elsewhere, copied into the waiting folder.
fn add(from: &Path, auto: Auto, white: bool, level: f32) -> Result<(Sheet, RgbImage)> {
    let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let data = std::fs::read(from).with_context(|| format!("couldn't read {name}"))?;
    let format = image::guess_format(&data).ok().filter(|f| matches!(f, image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::Tiff));
    let format = format.with_context(|| format!("{name} isn't a JPEG, PNG or TIFF picture"))?;
    let turned = image::ImageReader::with_format(std::io::Cursor::new(&data), format).into_decoder().and_then(|mut d| d.orientation()).ok();
    let file = store::new_file(match format {
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Png => "png",
        _ => "tif",
    })?;
    std::fs::write(&file, &data)?;
    let done = (|| {
        let long = |i: &RgbImage| i.width().max(i.height()) / 11;
        let mut dpi = flatterscan::stored_dpi(&data).map(|d| d.round() as u32);
        if turned.is_some_and(|t| t != image::metadata::Orientation::NoTransforms) {
            // A camera's note about which way is up: make it so, since many programs overlook it.
            let mut img = sheet::open(&file)?;
            img.apply_orientation(turned.unwrap());
            let d = dpi.unwrap_or(long(&img.to_rgb8())).max(72);
            dpi = Some(d);
            std::fs::write(&file, export::jpeg(&image::DynamicImage::ImageRgb8(img.into_rgb8()), d)?)?;
        }
        let dpi = match dpi {
            Some(d) => d,
            // No resolution in it: take it as a page about letter size.
            None => (long(&sheet::open(&file)?.into_rgb8())).max(72),
        };
        sheet_for(&file, dpi, auto, white, level).with_context(|| format!("couldn't use {name}"))
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&file);
    }
    done
}

impl Work {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Work { ctx, tx, rx }
    }

    fn run(&self, f: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            f(&|m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            })
        });
    }

    pub fn find(&self, typed: String) {
        self.run(move |send| {
            send(Msg::Scanners(if typed.trim().is_empty() {
                scanner::find()
            } else {
                Ok(vec![Scanner { name: typed.trim().into(), url: scanner::address(&typed) }])
            }))
        });
    }

    pub fn check(&self, url: String) {
        self.run(move |send| send(Msg::Ready(block(scanner::caps(&url)))));
    }

    pub fn scan(&self, url: String, caps: Caps, o: Opts, auto: Auto, white: bool, level: f32, instead_of: Option<String>) {
        self.run(move |send| {
            let done = (|| {
                let mut data = block(scanner::scan_page(&url, &caps, &o))?;
                let mut i = scanner::jpeg_info(&data)?;
                if flatterscan::stored_dpi(&data).is_none() {
                    // It doesn't say, so go by how wide it came out.
                    let seen = i.w * 300 / o.area.0.max(1);
                    i.dpi = caps.dpis.iter().copied().min_by_key(|d| d.abs_diff(seen)).unwrap_or(o.dpi);
                }
                if i.dpi.abs_diff(o.dpi) > 5 && caps.dpis.contains(&o.dpi) {
                    send(Msg::Note(format!("The scanner sent this at {} dpi instead of {}.", i.dpi, o.dpi)));
                }
                // More than was asked for: some scanners always send the whole glass.
                let want = (o.area.0 * i.dpi / 300, o.area.1 * i.dpi / 300);
                let much = i.w > want.0 + i.dpi / 8 || i.h > want.1 + i.dpi / 8;
                // Or color when B&W was asked for.
                let tint = !o.color && i.parts == 3;
                if much || tint {
                    let mut img = image::load_from_memory(&data)?;
                    if much {
                        img = img.crop_imm(0, 0, want.0.min(i.w), want.1.min(i.h));
                    }
                    if tint {
                        img = img.into_luma8().into();
                    }
                    data = export::jpeg(&img, i.dpi)?;
                }
                let file = store::new_file("jpg")?;
                std::fs::write(&file, &data).context("couldn't keep the scan")?;
                sheet_for(&file, i.dpi, auto, white, level)
            })();
            send(Msg::Scanned(done, instead_of));
        });
    }

    pub fn add(&self, files: Vec<PathBuf>, auto: Auto, white: bool, level: f32) {
        self.run(move |send| files.iter().for_each(|f| send(Msg::Added(add(f, auto, white, level)))));
    }

    /// The small copies of scans left from last time.
    pub fn small(&self, files: Vec<String>) {
        self.run(move |send| {
            for f in files {
                if let Ok(i) = sheet::open(&store::waiting().join(&f)) {
                    send(Msg::Small(f, shrunk(&i.into_rgb8(), SMALL)));
                }
            }
        });
    }

    pub fn large(&self, file: String) {
        self.run(move |send| {
            let img = sheet::open(&store::waiting().join(&file)).map(|i| shrunk(&i.into_rgb8(), LARGE));
            send(Msg::Large(file, img));
        });
    }

    pub fn edges(&self, file: String, dpi: u32) {
        self.run(move |send| {
            let b = sheet::open(&store::waiting().join(&file)).ok().and_then(|i| flatterscan::find_page(&i.into_rgb8(), Some(dpi as f32)));
            send(Msg::Edges(file, b));
        });
    }

    pub fn save(&self, sheets: Vec<Sheet>, dir: PathBuf, prefix: String, number: u32, f: Format) {
        self.run(move |send| send(Msg::Saved(export::save(&store::waiting(), &sheets, &dir, &prefix, number, f))));
    }

    /// The folder picker. Must be called from the window's own thread.
    pub fn pick_folder(&self, now: PathBuf) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        crate::dialogs::after_frame(move || {
            let mut d = rfd::FileDialog::new().set_title("Save scans in");
            if now.is_dir() {
                d = d.set_directory(&now);
            }
            if let Some(p) = d.pick_folder() {
                let _ = tx.send(Msg::Folder(p));
                ctx.request_repaint();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_notes_are_carried_out() {
        let dir = std::env::temp_dir().join(format!("flatterscan-work-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("FLATTERSCAN_DATA", &dir);
        let auto = Auto { edges: false, upright: false, straighten: false };
        let img = RgbImage::from_fn(400, 220, |x, _| image::Rgb([if x < 200 { 250 } else { 10 }; 3]));
        let mut plain = vec![];
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut plain), image::ImageFormat::Jpeg).unwrap();
        // The same with "turn me right" noted in it (EXIF orientation 6).
        let note = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let noted: Vec<u8> = [&plain[..2], note, &plain[2..]].concat();
        let (a, b, c) = (dir.join("plain.jpg"), dir.join("noted.jpg"), dir.join("text.jpg"));
        std::fs::write(&a, &plain).unwrap();
        std::fs::write(&b, noted).unwrap();
        std::fs::write(&c, "not a picture").unwrap();
        let s = add(&a, auto, false, 0.4).unwrap().0;
        assert_eq!((s.size, std::fs::read(store::waiting().join(&s.file)).unwrap()), ((400, 220), plain));
        let (s, small) = add(&b, auto, false, 0.4).unwrap();
        assert_eq!((s.size, s.turn), ((220, 400), 0));
        assert!(small.get_pixel(100, 50).0[0] > 200 && small.get_pixel(100, 350).0[0] < 50);
        assert!(add(&c, auto, false, 0.4).is_err());
        assert_eq!(std::fs::read_dir(store::waiting()).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
