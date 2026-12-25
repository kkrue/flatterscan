//! The slow jobs, each on a thread of its own, reporting back to the window.

use anyhow::{bail, Context, Result};
use eframe::egui;
use image::{imageops, ImageDecoder, RgbImage};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use crate::export::{self, Format};
use crate::preview::{self, Look};
use crate::scanner::{self, Caps, Opts, Scanner};
use crate::sheet::{self, Auto, Sheet};
use crate::store::{self, Join};
use crate::update::{self, Release};

/// Longest side of the picture kept for the bottom row, and for the large view.
const SMALL: u32 = 480;
const LARGE: u32 = 2200;

pub enum Msg {
    Scanners(Result<Vec<Scanner>>),
    /// Everything that answers now, every few seconds.
    Seen(Vec<Scanner>),
    /// What the scanner at this address can do.
    Ready(String, Result<Caps>),
    /// A finished scan and its small copy.
    Scanned(Result<(Sheet, RgbImage)>),
    /// A quick look at the whole glass.
    Previewed(Result<Look>),
    Cancelled,
    /// Something worth knowing about the scan that just came.
    Note(String),
    Added(Result<(Sheet, RgbImage)>),
    Small(String, RgbImage),
    /// The scan (without its dots, if that's asked for): a large copy, and the whole of it. Then whether there were dots.
    Large(String, bool, Result<(RgbImage, RgbImage, bool)>),
    /// Find Edges: what was found.
    Edges(String, Option<flatterscan::PageBox>),
    Saved(Result<(Vec<PathBuf>, u32)>),
    Folder(PathBuf),
    Made(Made),
    Editor(PathBuf),
    Newer(Release),
    Updated(Result<()>),
    Editing(Result<store::Edit>),
    Edited(PathBuf, Option<(std::time::SystemTime, u64)>, Result<(Sheet, RgbImage)>),
}

pub fn open_in(app: &Path, file: &Path) -> Result<()> {
    if cfg!(target_os = "macos") {
        let out = std::process::Command::new("open").arg("-a").arg(app).arg(file).output()?;
        if !out.status.success() {
            bail!("Couldn't open that in {}.", app.file_stem().unwrap_or_default().to_string_lossy());
        }
    } else {
        std::process::Command::new(app).arg(file).spawn().with_context(|| format!("couldn't start {}", app.display()))?;
    }
    Ok(())
}

/// What came of some scans.
pub struct Group {
    pub raws: Vec<Sheet>,
    pub sheets: Vec<(Sheet, RgbImage)>,
}

/// What Flatten, Split or Stitch came up with.
#[derive(Default)]
pub struct Made {
    pub groups: Vec<Group>,
    /// Scans it could do nothing with: they stay as they are.
    pub left: Vec<Sheet>,
    pub notes: Vec<String>,
}

/// A scan as it came off the glass (cropping and turning don't count here), and whether it's gray.
fn raw(s: &Sheet) -> Result<(RgbImage, bool)> {
    let img = sheet::open(&store::waiting().join(&s.file))?;
    let gray = !img.color().has_color();
    Ok((img.into_rgb8(), gray))
}

/// A picture made here, as a scan of its own. Kept as PNG, so nothing is lost on the way.
fn made(img: RgbImage, gray: bool, dpi: u32, turn: u32, level: f32) -> Result<(Sheet, RgbImage)> {
    let (size, small) = (img.dimensions(), shrunk(&img, SMALL));
    let file = store::new_file("png")?;
    std::fs::write(&file, export::png(&export::like(img, gray), dpi)?).context("couldn't keep the result")?;
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok((Sheet { file: name, size, dpi, turn, area: None, white: false, level, spread: false, mirror: false, smooth: false }, small))
}

/// Flat pages from one or two scans of the same place in a book.
fn book(raws: Vec<Sheet>, imgs: &[RgbImage], gray: bool, straighten: bool, notes: &mut Vec<String>) -> Result<Group> {
    let dpi = raws[0].dpi;
    let d = dpi as f32;
    let p = flatterscan::book_pages(imgs, &flatterscan::BookOptions { dpi: Some(d), ..Default::default() })?;
    // One page of a book usually brings a strip of the facing one along. That's not a page.
    let (l, r) = (p.left.width() as f32, p.right.width() as f32);
    let both = l.min(r) > 0.6 * l.max(r);
    if both {
        notes.extend(p.notes);
    }
    let mut sheets = vec![];
    for (img, keep, fold) in [(p.left, both || l > r, 2), (p.right, both || r > l, 0)] {
        if !keep {
            continue;
        }
        // Never anything off the side at the fold.
        let mut area = flatterscan::page_without_lid(&img, d, std::array::from_fn(|k| k == fold));
        if let Some(tilt) = straighten.then(|| flatterscan::text_tilt(&img, d)).flatten().filter(|t| t.to_degrees().abs() >= 0.15) {
            let (w, h) = (img.width() as f64, img.height() as f64);
            let b = area.get_or_insert(flatterscan::PageBox { x: w / 2.0, y: h / 2.0, w, h, angle: 0.0 });
            b.angle = tilt;
        }
        let (mut s, small) = made(img, gray, dpi, 0, raws[0].level)?;
        s.area = area;
        sheets.push((s, small));
    }
    Ok(Group { raws, sheets })
}

/// `with` is the scan before these: the first may be the same pages again, with the book turned around.
fn flatten(raws: Vec<Sheet>, with: Option<Sheet>, straighten: bool) -> Made {
    let mut m = Made::default();
    let mut last: Option<(Sheet, RgbImage, bool)> = with.and_then(|w| raw(&w).ok().map(|(i, g)| (w, i, g)));
    for s in raws {
        let done = (|| {
            let (img, gray) = raw(&s)?;
            if !flatterscan::has_fold(&img, Some(s.dpi as f32)) {
                last = None;
                bail!("nothing to flatten");
            }
            if let Some((p, pi, _)) = last.take().filter(|(p, pi, _)| p.dpi == s.dpi && flatterscan::same_spread(pi, &img, Some(s.dpi as f32))) {
                let imgs = [pi, img];
                let g = book(vec![p.clone(), s.clone()], &imgs, gray, straighten, &mut m.notes)?;
                m.groups.retain(|g| g.raws[0].file != p.file);
                return Ok(g);
            }
            let g = book(vec![s.clone()], std::slice::from_ref(&img), gray, straighten, &mut m.notes)?;
            last = Some((s.clone(), img, gray));
            Ok::<_, anyhow::Error>(g)
        })();
        match done {
            Ok(g) => m.groups.push(g),
            // Already flat (a brochure, a loose page), or not readable: it stays as it is, no fuss.
            Err(_) => m.left.push(s),
        }
    }
    m.notes.dedup();
    m
}

fn stitch(pieces: Vec<Sheet>) -> Result<Made> {
    if pieces.iter().any(|p| p.dpi != pieces[0].dpi) {
        bail!("The pieces have to be scanned at the same resolution.");
    }
    let mut gray = true;
    let mut imgs = vec![];
    for p in &pieces {
        let (i, g) = raw(p)?;
        gray &= g;
        imgs.push(i);
    }
    let (dpi, level) = (pieces[0].dpi, pieces[0].level);
    let out = flatterscan::stitch(&imgs, &flatterscan::StitchOptions { dpi: Some(dpi as f32), ..Default::default() })?;
    let mut notes = out.notes;
    match out.left_out.len() {
        0 => {}
        1 => notes.insert(0, "One piece matched none of the others.".into()),
        n => notes.insert(0, format!("{n} pieces matched none of the others.")),
    }
    let (mut raws, mut left) = (vec![], vec![]);
    for (i, p) in pieces.into_iter().enumerate() {
        if out.left_out.contains(&i) { left.push(p) } else { raws.push(p) }
    }
    Ok(Made { groups: vec![Group { raws, sheets: vec![made(out.image, gray, dpi, 0, level)?] }], left, notes })
}

fn split(scans: Vec<Sheet>) -> Result<Made> {
    let mut m = Made::default();
    for s in scans {
        let (img, gray) = raw(&s)?;
        let photos = flatterscan::split_photos(&img, &flatterscan::SplitOptions { dpi: Some(s.dpi as f32), ..Default::default() });
        if photos.is_empty() {
            m.notes.push("No photos found on that scan.".into());
            m.left.push(s);
            continue;
        }
        let mut sheets = vec![];
        for p in photos {
            m.notes.extend(p.note);
            // Which way up the glass was turned goes for every photo on it.
            sheets.push(made(p.image, gray, s.dpi, s.turn, s.level)?);
        }
        m.groups.push(Group { raws: vec![s], sheets });
    }
    m.notes.dedup();
    Ok(m)
}

pub struct Work {
    ctx: egui::Context,
    tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
}

fn block<T>(f: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(f)
}

/// Installs a newer version if there is one, and says which.
pub fn update_now() -> Result<Option<String>> {
    let Some(r) = block(update::check())? else { return Ok(None) };
    block(update::install(&r))?;
    Ok(Some(r.version))
}

fn shrunk(img: &RgbImage, most: u32) -> RgbImage {
    let k = most as f64 / img.width().max(img.height()) as f64;
    if k >= 1.0 {
        return img.clone();
    }
    imageops::thumbnail(img, ((img.width() as f64 * k) as u32).max(1), ((img.height() as f64 * k) as u32).max(1))
}

/// The resolution of a scan that doesn't say, and whether that's certain: its
/// size fits the area asked for, or the whole glass, at one the scanner has.
fn tell_dpi(size: (u32, u32), o: &Opts, caps: &Caps) -> (u32, bool) {
    let off = |d: u32, a: (u32, u32)| (a.0 * d / 300).abs_diff(size.0) + (a.1 * d / 300).abs_diff(size.1);
    let glass = (caps.max_w, caps.max_h);
    let best = caps.dpis.iter().flat_map(|d| [o.area, glass, (2550, 3300)].map(|a| (off(*d, a), *d))).min();
    match best {
        Some((off, d)) if off * 50 < size.0 + size.1 => (d, true),
        _ => ((size.0 * 300 / o.area.0.max(1)).max(50), false),
    }
}

/// A sheet for a file already in the waiting folder.
fn sheet_for(file: &Path, dpi: u32, auto: Auto, white: bool, level: f32) -> Result<(Sheet, RgbImage)> {
    let img = sheet::open(file)?.into_rgb8();
    let (area, turn) = sheet::look_at(&img, dpi, auto);
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let spread = flatterscan::is_spread(&img, Some(dpi as f32));
    Ok((Sheet { file: name, size: img.dimensions(), dpi, turn, area, white, level, spread, mirror: false, smooth: false }, shrunk(&img, SMALL)))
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
                scanner::find_all(false)
            } else {
                block(scanner::typed(&typed))
            }))
        });
    }

    /// Keeps an eye out for scanners being switched on and off, as long as the app runs.
    pub fn watch(&self) {
        self.run(|send| loop {
            if let Ok(l) = scanner::find_all(true) {
                send(Msg::Seen(l));
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        });
    }

    /// Looks for a newer version. No news, or no internet, goes unmentioned.
    pub fn look_for_update(&self) {
        self.run(|send| {
            if let Ok(Some(r)) = block(update::check()) {
                send(Msg::Newer(r));
            }
        });
    }

    pub fn update(&self, r: Release) {
        self.run(move |send| send(Msg::Updated(block(update::install(&r)))));
    }

    pub fn check(&self, url: String) {
        self.run(move |send| {
            let c = block(scanner::caps(&url));
            send(Msg::Ready(url, c))
        });
    }

    pub fn preview(&self, url: String, caps: Caps, color: bool, auto: Auto, stop: Arc<AtomicBool>) {
        self.run(move |send| {
            let done = (|| {
                let o = Opts { dpi: preview::coarse(&caps), color, area: (caps.max_w, caps.max_h), from: (0, 0) };
                let Some(mut data) = block(scanner::scan_page(&url, &caps, &o, &stop))? else { return Ok(None) };
                let mut i = scanner::jpeg_info(&data)?;
                if flatterscan::stored_dpi(&data).is_none() {
                    (i.dpi, _) = tell_dpi((i.w, i.h), &o, &caps);
                }
                if !color && i.parts == 3 {
                    data = export::jpeg(&image::load_from_memory(&data)?.into_luma8().into(), i.dpi)?;
                }
                let file = store::new_file("jpg")?;
                std::fs::write(&file, &data).context("couldn't keep the preview")?;
                Ok(Some(Look::new(sheet_for(&file, i.dpi, auto, false, 0.0)?.0, &caps)))
            })();
            send(match done {
                Ok(None) => Msg::Cancelled,
                Ok(Some(l)) => Msg::Previewed(Ok(l)),
                Err(e) => Msg::Previewed(Err(e)),
            });
        });
    }

    /// `look`: scan only what's in the box on this preview (`o` says which part that is).
    #[allow(clippy::too_many_arguments)]
    pub fn scan(&self, url: String, caps: Caps, o: Opts, look: Option<Look>, auto: Auto, white: bool, level: f32, stop: Arc<AtomicBool>) {
        self.run(move |send| {
            let done = (|| {
                let Some(mut data) = block(scanner::scan_page(&url, &caps, &o, &stop))? else { return Ok(None) };
                let mut i = scanner::jpeg_info(&data)?;
                let mut sure = true;
                if flatterscan::stored_dpi(&data).is_none() {
                    (i.dpi, sure) = tell_dpi((i.w, i.h), &o, &caps);
                }
                if i.dpi.abs_diff(o.dpi) > 5 && caps.dpis.contains(&o.dpi) {
                    send(Msg::Note(format!("The scanner sent this at {} dpi instead of {}.", i.dpi, o.dpi)));
                }
                // More than was asked for: some scanners always send the whole glass.
                let want = (o.area.0 * i.dpi / 300, o.area.1 * i.dpi / 300);
                let much = sure && (i.w > want.0 + i.dpi / 8 || i.h > want.1 + i.dpi / 8);
                // Or color when B&W was asked for.
                let tint = !o.color && i.parts == 3;
                if much || tint {
                    let mut img = image::load_from_memory(&data)?;
                    if much {
                        // A scanner that sent the whole glass anyway counts from its corner.
                        let all = i.w * 300 / i.dpi + 60 > caps.max_w && i.h * 300 / i.dpi + 60 > caps.max_h;
                        let (x, y) = if all { (o.from.0 * i.dpi / 300, o.from.1 * i.dpi / 300) } else { (0, 0) };
                        img = img.crop_imm(x, y, want.0.min(i.w - x.min(i.w)), want.1.min(i.h - y.min(i.h)));
                    }
                    if tint {
                        img = img.into_luma8().into();
                    }
                    data = export::jpeg(&img, i.dpi)?;
                }
                let file = store::new_file("jpg")?;
                std::fs::write(&file, &data).context("couldn't keep the scan")?;
                let Some(l) = look else { return sheet_for(&file, i.dpi, auto, white, level).map(Some) };
                let img = sheet::open(&file)?.into_rgb8();
                let coarse = sheet::open(&store::waiting().join(&l.sheet.file))?.into_rgb8();
                let mut s = Sheet { size: img.dimensions(), dpi: i.dpi, white, level, smooth: false, ..l.sheet.clone() };
                s.file = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                s.area = l.fit(&coarse, &img, i.dpi, o.from);
                if auto.upright && l.sheet.turn == l.found.1 {
                    // Easier to tell from the better picture, unless it was turned by hand.
                    s.turn = sheet::look_at(&img, i.dpi, Auto { edges: false, straighten: false, ..auto }).1;
                }
                s.spread = flatterscan::is_spread(&img, Some(i.dpi as f32));
                Ok(Some((s, shrunk(&img, SMALL))))
            })();
            send(match done {
                Ok(None) => Msg::Cancelled,
                Ok(Some(s)) => Msg::Scanned(Ok(s)),
                Err(e) => Msg::Scanned(Err(e)),
            });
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

    pub fn large(&self, file: String, dpi: u32, smooth: bool) {
        self.run(move |send| {
            let img = sheet::open(&store::waiting().join(&file)).map(|i| {
                let mut full = i.into_rgb8();
                let clean = if smooth { flatterscan::descreen(&full, dpi as f32) } else { None };
                let dots = clean.is_some();
                full = clean.unwrap_or(full);
                (shrunk(&full, LARGE), full, dots)
            });
            send(Msg::Large(file, smooth, img));
        });
    }

    /// Hands a copy of the scan, as it would be saved, to another app.
    pub fn edit(&self, s: Sheet, copy: PathBuf, app: PathBuf) {
        self.run(move |send| {
            let done = (|| {
                if let Some(d) = copy.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(&copy, export::picture(&store::waiting().join(&s.file), &s, Format::Png)?).context("couldn't make a copy to edit")?;
                open_in(&app, &copy)?;
                Ok(store::Edit { seen: store::stamp(&copy), from: s, now: None, copy })
            })();
            send(Msg::Editing(done));
        });
    }

    /// Takes in a copy that was saved over. `last` is the row's current version of it.
    pub fn edited(&self, e: store::Edit, last: Sheet) {
        self.run(move |send| {
            let seen = store::stamp(&e.copy);
            let done = (|| {
                let img = sheet::open(&e.copy)?;
                let gray = !img.color().has_color();
                let (mut s, small) = made(img.into_rgb8(), gray, e.from.dpi, 0, e.from.level)?;
                // What was done to an earlier edited version still fits if the size is the same.
                if e.now.as_ref() == Some(&last.file) && last.size == s.size {
                    s = Sheet { file: s.file, ..last };
                }
                Ok((s, small))
            })();
            send(Msg::Edited(e.copy, seen, done));
        });
    }

    /// Pick the app for Edit. Must be called from the window's own thread.
    pub fn pick_app(&self) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        crate::dialogs::after_frame(move || {
            let mut d = rfd::FileDialog::new().set_title("Edit scans in which app?");
            if cfg!(target_os = "macos") {
                d = d.set_directory("/Applications").add_filter("Apps", &["app"]);
            } else if cfg!(windows) {
                d = d.add_filter("Programs", &["exe"]);
            } else {
                d = d.set_directory("/usr/bin");
            }
            if let Some(p) = d.pick_file() {
                let _ = tx.send(Msg::Editor(p));
                ctx.request_repaint();
            }
        });
    }

    pub fn edges(&self, file: String, dpi: u32) {
        self.run(move |send| {
            let b = sheet::open(&store::waiting().join(&file)).ok().and_then(|i| sheet::edges(&i.into_rgb8(), dpi));
            send(Msg::Edges(file, b));
        });
    }

    pub fn save(&self, sheets: Vec<Sheet>, dir: PathBuf, prefix: String, number: u32, f: Format) {
        self.run(move |send| send(Msg::Saved(export::save(&store::waiting(), &sheets, &dir, &prefix, number, f))));
    }

    /// Flatten, split or stitch. If it fails, the scans stay as they are.
    pub fn join(&self, how: Join, raws: Vec<Sheet>, with: Option<Sheet>, straighten: bool) {
        self.run(move |send| {
            let all = raws.clone();
            let done = match how {
                Join::Flatten => Ok(flatten(raws, with, straighten)),
                Join::Split => split(raws),
                Join::Stitch => stitch(raws),
                Join::None => Ok(Made { left: raws, ..Default::default() }),
            };
            send(Msg::Made(done.unwrap_or_else(|e| Made { left: all, notes: vec![format!("{e:#}")], ..Default::default() })));
        });
    }

    /// The folder picker. Must be called from the window's own thread.
    pub fn pick_folder(&self, now: PathBuf) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        crate::dialogs::after_frame(move || {
            let mut d = rfd::FileDialog::new().set_title("Save scans in");
            // It isn't made until something is saved in it, and the picker can't start in a
            // folder that isn't there. If it can't be made, start as near to it as possible.
            let made = !now.is_dir() && std::fs::create_dir_all(&now).is_ok();
            if let Some(near) = now.ancestors().find(|p| p.is_dir()) {
                d = d.set_directory(near);
            }
            if let Some(p) = d.pick_folder() {
                if made && p != now {
                    // Not wanted after all. Only goes if it's empty.
                    let _ = std::fs::remove_dir(&now);
                }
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
    fn scans_that_do_not_say_their_resolution() {
        let caps = Caps { dpis: vec![100, 200, 300, 600], max_w: 2550, max_h: 3507, ..Default::default() };
        let photo = Opts { dpi: 300, color: true, area: (1200, 1800), from: (0, 0) };
        assert_eq!(tell_dpi((1200, 1800), &photo, &caps), (300, true));
        assert_eq!(tell_dpi((2400, 3600), &photo, &caps), (600, true));
        // Asked for a photo, sent the whole glass at 200.
        assert_eq!(tell_dpi((1700, 2338), &photo, &caps), (200, true));
        assert_eq!(tell_dpi((1978, 2576), &Opts { area: (2550, 3507), ..photo }, &caps), (232, false));
    }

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
