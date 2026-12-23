# FlatterScan

Cleans up flatbed scans. Everything runs on your own computer. No account, no
cloud, no AI service.

- **Split**: cover the glass with photos, scan once, get one straightened file each.
- **Stitch**: scan something too big for the glass in pieces, get one picture.
- **Book**: scan an open book, get two flat pages without the shadow at the fold,
  the lamp's glare, or the squeezed strip where the page rises off the glass.
- **Scan**: a simple window for a network scanner, with cropping, straightening and PDF.

## The scanner window

`./make-app.sh` builds FlatterScan.app (Mac) and puts it in Applications.

It works with flatbed scanners on your network that speak eSCL (AirScan), as most
made in the last ten years do. No driver needed. USB-only scanners aren't supported,
but pictures from anywhere can be dropped into the window.

- Pick the size, resolution, and color or B&W, then **Scan**. Each scan shows large, with
  a dashed box around what's kept: drag its sides, or draw a new one.
- By itself it finds the edges, turns text upright and straightens. Each can be switched off.
- **Flatten Book** makes two flat pages from a scan of an open book. If the second scan, with
  the book turned around, is in the row too, it's found and used by itself.
- **Stitch** joins overlapping pieces: click the first in the row, Shift-click the last, then Stitch.
- **Split Photos** makes one straightened picture of each photo on the glass.
- These work from the scans as they came off the glass, whatever crop or turn is set.
- **Magnifier** shows every pixel of the scan beside the pointer, with the crop box's edge.
- **Mirror** flips a scan left to right.
- **Edit in...** opens the scan in another app, as a PNG with everything done to it so far. Save it
  there under the same name and it's replaced here too.
- **Descreen** takes out the dots of printed pictures. It finds how fine they are by itself and
  leaves anything without dots alone. Best on scans of 600 dpi and up.
- **Whiten paper** takes out the paper's color and print showing through from the back.
- Every scan waits in the row along the bottom. Drag to reorder. They're still there if you quit.
- **Save** makes numbered pictures (`Trip-001.jpg`, `Trip-002.jpg`...) or one PDF of them all.
  You choose the prefix; the number counts on, and Reset starts it at 1. Nothing is ever
  overwritten: taken numbers are skipped.
- **Bring Back** undoes the last save's clearing of the row, delete, flatten, stitch, split or edit.

## Photos

`flatterscan split scan.jpg` makes `scan-1.jpg`, `scan-2.jpg`... beside the scan, in
reading order. Give it as many scans as you like. The scans are never changed.

- Leave a small gap between photos: 1/8 inch is comfortable. Crooked is fine.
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

## As a library

    let pages = flatterscan::book_pages(&[scan1, scan2], &flatterscan::BookOptions::default())?;
    pages.left.save("left.png")?;

Pictures in, pictures out: no windows, files or settings of its own.

MIT license.
