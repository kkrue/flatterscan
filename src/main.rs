//! Command line for the Platen library.
use anyhow::{bail, Context, Result};
use platen::{book_pages, write_pdf, BookOptions};
use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};

const HELP: &str = "platen - makes flatbed scans of books look flat

  platen book SCAN [SCAN2] [-o OUT]

Scan the open book, turn the book around on the glass, scan it again, and give
both files here. One scan also works, but glossy paper may keep some lamp glare.

  -o OUT          OUT.pdf for a two-page PDF, or OUT.png / .jpg / .tif for two
                  pictures (OUT-left, OUT-right). Default: FIRST-pages.pdf

You shouldn't normally need these:
  --turn N        quarter turns clockwise that put the first scan upright (0-3)
  --dpi N         resolution of the scans, if the file has it wrong
  --crop W,P      millimetres to cut at the fold on white pages and picture pages
  --unsqueeze N   how much to widen the strip by the fold (default 0.27, 0 = off)
  --sharpen N     how much to sharpen it (default 1, 0 = off)
  --keep-white    leave the paper colour as scanned
";

fn main() {
    if let Err(e) = run() {
        eprintln!("platen: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("book") => {}
        Some("--version") => {
            println!("platen {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        None | Some("-h" | "--help" | "help") => {
            print!("{HELP}");
            return Ok(());
        }
        Some(x) => bail!("unknown command \"{x}\"; try: platen --help"),
    }
    let mut opt = BookOptions::default();
    let mut out: Option<PathBuf> = None;
    let mut files: Vec<PathBuf> = Vec::new();
    while let Some(a) = args.next() {
        let mut val = || args.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "-o" => out = Some(val()?.into()),
            "--turn" => opt.turns = Some(val()?.parse().context("--turn takes 0 to 3")?),
            "--dpi" => opt.dpi = Some(val()?.parse().context("--dpi takes a number")?),
            "--unsqueeze" => opt.unsqueeze = val()?.parse().context("--unsqueeze takes a number")?,
            "--sharpen" => opt.sharpen = val()?.parse().context("--sharpen takes a number")?,
            "--keep-white" => opt.whiten = false,
            "--crop" => {
                let v = val()?;
                let (w, p) = v.split_once(',').unwrap_or((&v, &v));
                opt.crop_mm = (w.parse().context("--crop takes millimetres")?, p.parse().context("--crop takes millimetres")?);
            }
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            x if x.starts_with('-') => bail!("unknown option {x}; try: platen --help"),
            _ => files.push(a.into()),
        }
    }
    if files.is_empty() || files.len() > 2 {
        bail!("give one or two scans of the same spread");
    }
    if opt.dpi.is_none() {
        opt.dpi = stored_dpi(&files[0]);
    }
    let scans = files
        .iter()
        .map(|f| Ok(image::ImageReader::open(f).and_then(|r| r.with_guessed_format()).with_context(|| f.display().to_string())?.decode().with_context(|| f.display().to_string())?.to_rgb8()))
        .collect::<Result<Vec<_>>>()?;
    let pages = book_pages(&scans, &opt)?;
    for n in &pages.notes {
        eprintln!("Note: {n}");
    }
    let stem = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let out = out.unwrap_or_else(|| files[0].with_file_name(format!("{}-pages.pdf", stem(&files[0]))));
    let ext = out.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if ext == "pdf" {
        let mut f = BufWriter::new(File::create(&out).with_context(|| out.display().to_string())?);
        write_pdf(&[&pages.left, &pages.right], pages.dpi, 93, &mut f)?;
        println!("{}", out.display());
        return Ok(());
    }
    for (img, side) in [(&pages.left, "left"), (&pages.right, "right")] {
        let p = out.with_file_name(format!("{}-{side}.{ext}", stem(&out)));
        if matches!(ext.as_str(), "jpg" | "jpeg") {
            let f = BufWriter::new(File::create(&p)?);
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 95);
            e.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(pages.dpi.round() as u16));
            e.encode_image(img)?;
        } else {
            img.save(&p).with_context(|| p.display().to_string())?;
        }
        println!("{}", p.display());
    }
    Ok(())
}

/// The resolution a scanner wrote into a JPEG, if it did.
fn stored_dpi(p: &Path) -> Option<f32> {
    let mut b = [0u8; 18];
    File::open(p).ok()?.read_exact(&mut b).ok()?;
    if b[..4] != [0xFF, 0xD8, 0xFF, 0xE0] || &b[6..10] != b"JFIF" {
        return None;
    }
    let d = u16::from_be_bytes([b[14], b[15]]) as f32;
    let d = match b[13] {
        1 => d,
        2 => d * 2.54,
        _ => return None,
    };
    // 72 and 96 are usually a program's filler, not a scanner's setting.
    (d >= 100.0).then_some(d)
}
