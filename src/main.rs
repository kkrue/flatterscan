//! Command line for the FlatterScan library.
use anyhow::{bail, Context, Result};
use flatterscan::{book_pages, BookOptions, split_photos, SplitOptions, stitch, StitchOptions, write_pdf};
use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};

const HELP: &str = "flatterscan - cleans up flatbed scans

  flatterscan split SCAN...  [-o OUT]     a glass full of photos, one file each
  flatterscan book SCAN [SCAN2] [-o OUT]  an open book, two flat pages
  flatterscan stitch PIECE PIECE...       overlapping pieces of something big, one picture

SPLIT
Lay photos on the glass with a small gap between them. Crooked is fine.

  -o OUT.jpg      makes OUT-1.jpg, OUT-2.jpg... (or .png, .tif)
                  Default: named after each scan, beside it
  --dpi N         resolution of the scans, if the file has it wrong
  --trim N        millimetres to shave off every edge (default 0.2)

STITCH
Overlap neighbouring pieces by about a fifth. Any order, turned any way.

  -o OUT          OUT.jpg, .png, .tif or .pdf. Default: FIRST-stitched.jpg
  --turn N        quarter turns clockwise for the result (0-3), if it's sideways
  --dpi N         resolution of the scans, if the file has it wrong
  --no-trim       keep the bare glass around the sheet

BOOK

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
        eprintln!("flatterscan: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("book") => {}
        Some("split") => return split(args),
        Some("stitch") => return stitch_cmd(args),
        // For testing: the paper found on each scan; what's kept goes beside it as .cut.png.
        Some("page") => {
            for f in args.map(PathBuf::from) {
                let img = load(&f)?;
                let start = std::time::Instant::now();
                match flatterscan::find_page(&img, stored_dpi(&f)) {
                    Some(b) => {
                        println!("{}: {b:?} in {:?}", f.display(), start.elapsed());
                        flatterscan::cut_page(&img, &b).save(f.with_extension("cut.png"))?;
                    }
                    None => println!("{}: kept whole, in {:?}", f.display(), start.elapsed()),
                }
            }
            return Ok(());
        }
        // For testing: what FlatterScan makes of each file, and which belong together.
        Some("check") => {
            let files: Vec<PathBuf> = args.map(PathBuf::from).collect();
            let imgs = files.iter().map(|f| load(f)).collect::<Result<Vec<_>>>()?;
            for (f, i) in files.iter().zip(&imgs) {
                let d = stored_dpi(f);
                println!("{}: spread {}, picture {}", f.display(), flatterscan::is_spread(i, d), flatterscan::is_picture(i, d));
            }
            for a in 0..imgs.len() {
                for b in a + 1..imgs.len() {
                    if flatterscan::same_spread(&imgs[a], &imgs[b], stored_dpi(&files[a])) {
                        println!("same: {} + {}", files[a].display(), files[b].display());
                    }
                }
            }
            return Ok(());
        }
        Some("--version") => {
            println!("flatterscan {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        None | Some("-h" | "--help" | "help") => {
            print!("{HELP}");
            return Ok(());
        }
        Some(x) => bail!("unknown command \"{x}\"; try: flatterscan --help"),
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
            x if x.starts_with('-') => bail!("unknown option {x}; try: flatterscan --help"),
            _ => files.push(a.into()),
        }
    }
    if files.is_empty() || files.len() > 2 {
        bail!("give one or two scans of the same spread");
    }
    if opt.dpi.is_none() {
        opt.dpi = stored_dpi(&files[0]);
    }
    let scans = files.iter().map(|f| load(f)).collect::<Result<Vec<_>>>()?;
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
        save(img, &p, pages.dpi)?;
    }
    Ok(())
}

fn load(f: &Path) -> Result<image::RgbImage> {
    let name = || f.display().to_string();
    Ok(image::ImageReader::open(f).and_then(|r| r.with_guessed_format()).with_context(name)?.decode().with_context(name)?.to_rgb8())
}

fn save(img: &image::RgbImage, p: &Path, dpi: f32) -> Result<()> {
    let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if matches!(ext.as_str(), "jpg" | "jpeg") {
        let f = BufWriter::new(File::create(p).with_context(|| p.display().to_string())?);
        let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 95);
        e.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(dpi.round() as u16));
        e.encode_image(img)?;
    } else {
        img.save(p).with_context(|| p.display().to_string())?;
    }
    println!("{}", p.display());
    Ok(())
}

fn stitch_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut opt = StitchOptions::default();
    let (mut out, mut files): (Option<PathBuf>, Vec<PathBuf>) = (None, Vec::new());
    while let Some(a) = args.next() {
        let mut val = || args.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "-o" => out = Some(val()?.into()),
            "--dpi" => opt.dpi = Some(val()?.parse().context("--dpi takes a number")?),
            "--turn" => opt.turns = Some(val()?.parse().context("--turn takes 0 to 3")?),
            "--no-trim" => opt.trim = false,
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            x if x.starts_with('-') => bail!("unknown option {x}; try: flatterscan --help"),
            _ => files.push(a.into()),
        }
    }
    if files.len() < 2 {
        bail!("give two or more overlapping pieces");
    }
    opt.dpi = opt.dpi.or_else(|| stored_dpi(&files[0]));
    let pieces = files.iter().map(|f| load(f)).collect::<Result<Vec<_>>>()?;
    let s = stitch(&pieces, &opt)?;
    for i in &s.left_out {
        eprintln!("Note: {} matched none of the others, so it was left out.", files[*i].display());
    }
    s.notes.iter().for_each(|n| eprintln!("Note: {n}"));
    let stem = files[0].file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let out = out.unwrap_or_else(|| files[0].with_file_name(format!("{stem}-stitched.jpg")));
    eprintln!("{} x {} dots, pieces agree within {:.2} mm", s.image.width(), s.image.height(), s.error_mm);
    if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        write_pdf(&[&s.image], s.dpi, 93, &mut BufWriter::new(File::create(&out)?))?;
        println!("{}", out.display());
        return Ok(());
    }
    save(&s.image, &out, s.dpi)
}

fn split(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut opt = SplitOptions::default();
    let (mut out, mut files): (Option<PathBuf>, Vec<PathBuf>) = (None, Vec::new());
    while let Some(a) = args.next() {
        let mut val = || args.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "-o" => out = Some(val()?.into()),
            "--dpi" => opt.dpi = Some(val()?.parse().context("--dpi takes a number")?),
            "--trim" => opt.trim_mm = val()?.parse().context("--trim takes millimetres")?,
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(());
            }
            x if x.starts_with('-') => bail!("unknown option {x}; try: flatterscan --help"),
            _ => files.push(a.into()),
        }
    }
    if files.is_empty() {
        bail!("give at least one scan");
    }
    let mut n = 0;
    for f in &files {
        let mut o = opt.clone();
        o.dpi = o.dpi.or_else(|| stored_dpi(f));
        let photos = split_photos(&load(f)?, &o);
        if photos.is_empty() {
            eprintln!("Note: no photos found in {}", f.display());
        }
        let base = out.clone().unwrap_or_else(|| f.with_extension("jpg"));
        if out.is_none() {
            n = 0;
        }
        let ext = base.extension().unwrap_or_default().to_string_lossy().into_owned();
        let ext = if ext.is_empty() { "jpg".into() } else { ext };
        for p in &photos {
            n += 1;
            let name = format!("{}-{n}.{ext}", base.file_stem().unwrap_or_default().to_string_lossy());
            save(&p.image, &base.with_file_name(&name), p.dpi)?;
            if let Some(note) = &p.note {
                eprintln!("Note: {name}: {note}");
            }
        }
    }
    Ok(())
}

/// The resolution a scanner wrote into a JPEG, if it did.
fn stored_dpi(p: &Path) -> Option<f32> {
    let mut b = [0u8; 18];
    File::open(p).ok()?.read_exact(&mut b).ok()?;
    flatterscan::stored_dpi(&b)
}
