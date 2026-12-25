# To do

Agreed order (Dec 22, 2026). Each step waits for a go-ahead.

- [ ] Book pages: try two or three other books (plain text, white pages both sides, old yellow paper, a small book that leaves glass showing)
- [x] Split: a glass full of photos, chopped into one straightened file each (Dec 22, 2026)
- [x] Stitch: overlapping pieces of a map or big page, any order or rotation (Dec 22, 2026; first real test a calendar page in four pieces)
- [ ] Stitch: nudge a piece by hand; crop by hand
- [x] Scanner window (app/, Dec 22, 2026): size, resolution, color/B&W, preview with crop box, row of scans, upright, straighten, whiten paper, numbered names, JPEG/PNG/one PDF
- [x] Flatten Book, Stitch and Split Photos in the scanner window (Dec 22, 2026)
- [x] From Epson Scan: mirror, magnifier (1:1, follows the pointer), descreen; plus Edit in another app (Dec 22, 2026)
- [x] New layout: groups, icon strip, Options and Settings dialogs, delay, Scan clears / Add Page adds, Flatten for one page with the lid open (Dec 22, 2026)
- [x] Undo and Redo instead of Bring Back; no X in the preview, Delete key with a tooltip (Dec 22, 2026)
- [x] Windows version with installer (Dec 22, 2026); runs on a real PC
- [x] Find Edges and Split on a lid that's gray in places, like the Epson's; the view centers on what was scanned and turns it on the spot; scanners come and go in the list as they're switched on and off; Cancel while scanning (Dec 23, 2026; for 0.1.2)
- [x] Preview: a quick coarse scan of the whole glass, the edges found or a box drawn, then Scan or Add Page scans only the box (Dec 23, 2026; for 0.1.2)
- [x] Smarter Find Edges, from the outside in: spreads inward from the edge of the glass through whatever is calm, then settles on the straight edges around what's left. Any lid, or none (Dec 23, 2026; for 0.1.2)
- [ ] Crop box: Enter makes the rest of the scan disappear, leaving only what's inside the box. As in DocBox: for good, the cropped-out part isn't kept, so Undo can't bring it back (Dec 23, 2026; for a later version)
- [x] Find Edges by lines first, Kurt's idea: from each side inward to the first step, then semi-continuous lines through those spots; a side must stop where its neighbours are (Dec 23, 2026; for 0.1.2). Released in 0.1.2; DocBox uses it since its 0.1.1. Recipe Box doesn't look for edges
- [ ] Descreen: try it on a real 600 dpi scan of something printed
- [x] Scanner window: try it on the real scanner, photo sizes and 600 dpi especially (Dec 23, 2026, on the Brother and the Epson)
- [ ] Scanner window: 1200 x 1200 dpi on the Brother (not yet). Over eSCL it only offers 100 to 600, so this needs Brother's own protocol on TCP 54921
- [x] Updates itself from GitHub releases (Dec 22, 2026)
- [x] GitHub (Dec 22, 2026)
- [x] Linux versions, x86_64 and arm64 (Dec 23, 2026); used on a Raspberry Pi
- [x] Plug into Recipe Box (Dec 22, 2026)
- [x] Plug into DocBox (Dec 22, 2026; the new edge finder Dec 23)
- [x] Windows: scan through the Windows scanner driver (WIA) too, USB ones included (Dec 24, 2026; for 0.1.3). app/src/wia.rs is the same file as in Recipe Box. Tried on an Epson ET-2400
- [x] The folder button opens the save folder even before anything has been saved in it (Dec 24, 2026; for 0.1.3)

Ideas
- Show the suggested cut at the fold and let it be dragged (scanner window)
- Trim bare scanner glass around small books
- Front and back of postcards: dropped (no postcards left to scan)
