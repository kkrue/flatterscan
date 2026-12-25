# FlatterScan

Cleans up flatbed scans. Everything runs on your own computer. No account, no
cloud, no AI service.

- **Split**: cover the glass with photos, scan once, get one straightened file each.
- **Stitch**: scan something too big for the glass in pieces, get one picture.
- **Book**: scan an open book, get two flat pages without the shadow at the fold,
  the lamp's glare, or the squeezed strip where the page rises off the glass.
- **Scan**: a simple window for a network scanner, with cropping, straightening and PDF.

## The scanner window

Download it from [Releases](https://github.com/kkrue/flatterscan/releases/latest):

- **Mac** (Apple chips): `FlatterScan-mac.zip`. Unzip it and drag FlatterScan into Applications.
  The app isn't registered with Apple, so macOS stops it the first time: open System Settings,
  Privacy & Security, scroll down and click Open Anyway.
- **Windows** 10 and 11: `FlatterScan-Setup-<version>.exe`. If Windows says it protected your PC,
  click More info, then Run anyway.
- **Linux**: `FlatterScan-linux-x86_64.tar.gz` for ordinary PCs, `FlatterScan-linux-arm64.tar.gz` for the
  Raspberry Pi with a 64-bit system. Unpack it and run `./install.sh` in its folder, without sudo.
  It goes in the menu under Graphics; `./install.sh --remove` takes it out again.
  Tested on Raspberry Pi OS and Ubuntu. Others should work if they're from about 2018 or later.

When it starts it looks here for a newer version, and asks before installing it.

It works with flatbed scanners on your network that speak eSCL (AirScan), as most
made in the last ten years do. No driver needed. On Windows it also uses any scanner that
Windows has a driver for, USB ones included: if Windows Fax and Scan can use it, FlatterScan
should too. On a Mac and Linux, USB-only scanners aren't supported, but pictures
from anywhere can be dropped into the window.

- Pick the size, resolution, and color or B&W, then **Scan**. Each scan shows large, with
  a dashed box around what's kept: drag its sides, or draw a new one.
- **Preview** takes a quick, coarse look at the whole glass. Draw a box around what you want, or use the one it
  finds, and **Scan** does only that part, which is much faster on a slow scanner.
- **Delay** gives you time to get to the scanner and hold a book down.
- **Scan** starts over with an empty row. **Add Page** scans another one into it, for a PDF of several pages.
- By itself it finds the edges, turns text upright and straightens. Each can be switched off.
- Beside the scan: turn, mirror, and a magnifier that shows every pixel where you point.
- **Edit** opens the scan in the app named in Settings, as a PNG with everything done to it so far.
  Save it there under the same name and it's replaced here too.
- **Options**, which go for every scan until you untick them:
  - *Whiten paper* takes out the paper's color and print showing through from the back.
  - *Descreen* takes out the dots of printed pictures. It finds how fine they are by itself and
    leaves anything without dots alone. Best on scans of 600 dpi and up.
  - *Flatten* takes the shadow and squeeze at the fold out of a book page, and drops the strip of the
    facing page and the open lid around it. A scan of a whole spread gives two pages, and a flat page is left alone. If there's glare
    left, turn the book around and use Add Page: the two scans are combined.
  - *Split* makes one straightened picture of each photo on the glass.
  - *Stitch* joins pieces: Scan the first, then Add Piece for the others.
  - Unticking Flatten, Split or Stitch gives back the plain scans.
- Every scan waits in the row along the bottom. Drag to reorder. They're still there if you quit.
- **Save** makes numbered pictures (`Trip-001.jpg`, `Trip-002.jpg`...) or one PDF of them all.
  You choose the prefix; the number counts on, and Reset starts it at 1. Nothing is ever
  overwritten: taken numbers are skipped.
- Saving leaves the row as it is, so the same scans can be saved again another way.
- **Undo** and **Redo** step through every change to the row: scans, crops, turns, deletes, options,
  edits. They're kept if you quit.
- The Delete key removes the chosen scan from the row.

## Photos

`flatterscan split scan.jpg` makes `scan-1.jpg`, `scan-2.jpg`... beside the scan, in
reading order. Give it as many scans as you like. The scans are never changed.

- Leave a small gap between photos: 3 mm is comfortable. Crooked is fine.
- No dark paper needed. White borders stay on.
- Photos keep the way up they had on the glass.
- Photos that touch come out as one. FlatterScan says so when the shape gives it away,
  but two touching prints of the same width look like one tall print.

## Maps, posters, anything bigger than the glass

`flatterscan stitch piece1.jpg piece2.jpg ... -o map.jpg` joins the pieces.

- Overlap neighbours by about a fifth (4 cm or more). Something must be printed there: blank
  paper or plain sky gives nothing to match.
- Any order, and pieces may be turned any way.
- Use the same resolution for all of them.
- It says if a piece matches none of the others, or if part of the sheet was never scanned.
- The result lies the way the first piece did unless there's text to go by. `--turn 1` turns it a quarter to the right.

## Books

1. Lay the open book on the glass and scan it. Press a little; no need to smash it.
2. Turn the book around (half a turn) and scan again.
3. `flatterscan book scan1.jpg scan2.jpg -o recipe.pdf`

Either scan may be first, sideways or upside down. Two scans matter because the
lamp shines from one side: each page faces away from it once. They also let each
page fit fully on the glass once. One scan works too, but glossy pages may keep
a grey band of glare.

`-o name.pdf` makes a two-page PDF; `-o name.png` (or `.jpg`, `.tif`) makes
`name-left` and `name-right`. See `flatterscan --help` for the rest.

Print that was too far off the glass is out of focus. FlatterScan sharpens it a bit,
but it won't invent letters. Press harder there, or use a scanner that sees deeper.

## Building it yourself

With [Rust](https://rustup.rs) installed, on a Mac:

- `./make-app.sh` builds FlatterScan.app and puts it in Applications.
- `./make-windows.sh` makes the Windows program and its installer in `target/windows`.
  It needs `rustup target add x86_64-pc-windows-gnu` and `brew install mingw-w64 makensis` once.
- `./make-linux.sh` makes both Linux versions, on a Mac or on Linux. It needs Python 3 and
  `rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu` once.
- `./make-release.sh "What's new"` publishes the version in `app/Cargo.toml` as a GitHub release,
  which is where copies of FlatterScan get their updates.
- `cargo build --release` builds just the command line tool, `target/release/flatterscan`.

Setting `FLATTERSCAN_NO_UPDATE` turns the update check off.

## As a library

    let pages = flatterscan::book_pages(&[scan1, scan2], &flatterscan::BookOptions::default())?;
    pages.left.save("left.png")?;

Pictures in, pictures out: no windows, files or settings of its own.

MIT license.
