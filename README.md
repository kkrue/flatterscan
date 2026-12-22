# Platen

Makes flatbed scans of books look flat. It removes the dark shadow at the fold,
the scanner lamp's glare on glossy paper, and the squeezed strip where the page
rises off the glass, then gives you one finished picture per page.

Everything runs on your own computer. No account, no cloud, no AI service.

## Scanning

1. Lay the open book on the glass and scan it. Press a little; no need to smash it.
2. Turn the book around (half a turn) and scan again.
3. `platen book scan1.jpg scan2.jpg -o recipe.pdf`

Either scan may be first, sideways or upside down. Two scans matter because the
lamp shines from one side: each page faces away from it once. They also let each
page fit fully on the glass once. One scan works too, but glossy pages may keep
a grey band of glare.

`-o name.pdf` makes a two-page PDF; `-o name.png` (or `.jpg`, `.tif`) makes
`name-left` and `name-right`. See `platen --help` for the rest.

## What it can't fix

Print that was too far off the glass is out of focus. Platen sharpens it a bit,
but it won't invent letters. Press harder there, or use a scanner that sees deeper.

## As a library

    let pages = platen::book_pages(&[scan1, scan2], &platen::BookOptions::default())?;
    pages.left.save("left.png")?;

Pictures in, pictures out: no windows, files or settings of its own.

MIT license.
