<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/prtm-dark.svg">
    <img src="assets/prtm.svg" width="56" height="56" align="middle" alt="">
  </picture>
  Printarium
</h1>

<p align="center">
  <a href="https://www.rust-lang.org/"><img alt="Rust edition 2024" src="https://img.shields.io/badge/Rust-2024-B74720?logo=rust&amp;logoColor=white"></a>
  <a href="https://github.com/Printarium/Printarium/releases/latest"><img alt="Latest Printarium release" src="https://img.shields.io/github/v/release/Printarium/Printarium?color=1936CD"></a>
  <a href="https://typst.app/"><img alt="Typst 0.15.1" src="https://img.shields.io/badge/Typst-0.15.1-167E89?logo=typst&amp;logoColor=white"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-257146"></a>
</p>

Printarium turns a paper design into print PDFs, cutting and creasing paths, ink separations and a folded 3D model. Write the shape and artwork in a PF file. Add a project file (`Printarium.pm`) when you want several editions, multiple exports or a named output profile.

[Install](#install) · [First folding card](#your-first-folding-card) · [User guide][guide] · [Manual](docs/README.md) · [PF API](docs/pf/standard-library.md) · [PM reference](docs/guide/projects.md#preferences)

[![Printarium Pack with its windowed sleeve, user guide and both sides of the USB card](https://raw.githubusercontent.com/Printarium/Printarium-Pack/main/docs/pack.png)](#printarium-pack)

## Install

[Download an installer or portable archive](docs/guide/install.md) for Windows x64, macOS on Intel or Apple silicon, or Linux x64. Every package includes Typst, the PF modules, a language server and the folding card. After installation, open a new terminal and run `prtm --version`.

[Build from source](docs/engine/build.md) · [VS Code](docs/guide/install.md#vs-code) · [Codex](docs/guide/install.md#codex)

## Your first folding card

Start in a new folder. [Copy the sample files](docs/guide/install.md#build-a-sample) or save the code below as `card.pf`. The two panels share a crease. Each printed patch sits 5 mm inside its panel.

<!-- example folding-card/card.pf -->

```pf
input w: Length = 40mm
input h: Length = 50mm

stock = bifold(size(w, h))
inks = [color.black(), spot("Lake Blue", "#12659A")]
patches = for i in 0..2
  area = rect(point(i * w + 5mm, 5mm), size(w - 10mm, h - 10mm))
  fill(area, inks[i])

emit card = [part(stock, front = patches)]
```

Run these commands in the folder containing `card.pf`.

```sh
prtm check card.pf
prtm build card.pf
prtm build card.pf --view proof
prtm build card.pf --view plates
prtm build card.pf --view model
```

| Open | What to look for |
| --- | --- |
| `build/card.pdf` | An 80 × 50 mm page with Black on the left and Lake Blue on the right |
| `build/card-marks.pdf` | An outer cut and a crease 40 mm from the left edge |
| `review/proof/card/card-front.pdf` | The crease between the two patches |
| `review/plates/card/` | A vector PDF and a grayscale PNG for each ink |
| `review/model/card/model.glb` | Two panels at 90°, with a depth of 40 mm |

Change `w` to `35mm` and build again. The trim becomes 70 × 50 mm, the crease moves to 35 mm and both patches become 25 mm wide. Restore `40mm` before the next example.

## Export a layered PDF

Save this as `Printarium.pm` beside `card.pf`. If you copied the packaged project, add the `scores` export to the end. Both exports read the same group, so the crease appears in the layered PDF and in its own file.

<!-- example folding-card/Printarium.pm -->

```pm
entry Card "card.pf"

export card from Card.card
  take all

export scores from Card.card
  take crease
```

Run `prtm build --out layered`. In `layered/card.pdf`, toggle Artwork, Cut and Crease. The second PDF, `layered/scores.pdf`, contains only the fold line in the same page coordinates. Use `prtm build card.pf` to build the standalone design or `prtm build --export scores --out die` for just the crease.

[File rules](docs/guide/projects.md) · [Processing steps](docs/guide/outputs.md#processing-steps) · [PDF/X-4 and ICC profiles](docs/guide/preflight.md#pdfx-4)

## Pages and sheets

Start in a new folder. Put a self-contained `book.typ` there, or use the [two-page example](docs/pf/graphics.md#multipage-documents). Save `emit art.pages("book.typ")` in `reader.pf` and run `prtm build reader.pf`. Each page of the document becomes a page in `build/reader.pdf`.

For both reading order and saddle stitch, save the following as `book.pf`. Use `art.pages("book.pdf")` for a PDF source.

```pf
from std.binding import saddle

pages = art.pages("book.typ")
emit reader = pages
emit sheets = saddle.impose(pages)
```

Save the file rules in `Printarium.pm`.

```pm
entry Book "book.pf"
export reader from Book.reader
export sheets from Book.sheets
```

Run `prtm build --out booklet`. With a 32-page A5 document, `booklet/reader.pdf` contains pages 1–32. The 16 sides in `booklet/sheets.pdf` start with pages 32 and 1. The last side puts pages 16 and 17 together.

[PF syntax](docs/pf/language.md) · [Page order](docs/guide/projects.md#collecting-print-pages) · [PF modules](library/README.md) · [Six labels](library/examples/labels.pf)

## Complete example projects

Each folder includes a `Printarium.pm`. From the repository root run `prtm build tests/fixtures/samples/carton/Printarium.pm --out out/carton`. Use a different output directory for each example. The projects use ordinary PDFs so you can try them without a press profile. The [end-to-end tests](tests/native.rs) also exercise PDF/X-4 with a synthetic test profile.

| Project | What to try |
| --- | --- |
| [Carton and tape](tests/fixtures/samples/carton/) | Change the board thickness and compare the developed panel positions, glue area and assembled GLB. |
| [Mixed labels](tests/fixtures/samples/decals/) | Leave a slot empty. Check the mirrored backs, three white bases, two varnish masks and three code positions. |
| [Booklet](tests/fixtures/samples/folio/) | Compare 14 reading pages with eight imposed sides and a folded cover. |
| [Hangtag](tests/fixtures/samples/tag/) | Change the text near a hole and watch the artwork and cutting die grow together. |
| [Tickets](tests/fixtures/samples/tickets/) | Combine three tickets in one artwork file and export individual tear lines and scratch masks. |

The booklet, hangtag and tickets use Typst. All distributed installers include it.

## Printarium Pack

[Printarium Pack][pack] includes the [user guide][guide] and a USB card. Look through the round window in the sleeve. The two orange wings are cutouts in the cover. Turn the cover to see the circle that supplies their colour.

[![The closed guide and the first page, shown side by side](https://raw.githubusercontent.com/Printarium/Printarium-Pack/main/docs/window.png)](https://github.com/Printarium/Printarium-Pack/tree/main/book)

[Build the Pack](https://github.com/Printarium/Printarium-Pack#build-from-source) · [Book sources](https://github.com/Printarium/Printarium-Pack/tree/main/book) · [Print files](https://github.com/Printarium/Printarium-Pack/releases/latest) · [Contributing](CONTRIBUTING.md)

## License

[MIT](LICENSE) © 2026 Printarium. See [font licenses](licenses/README.md) for the bundled typefaces.

[pack]: https://github.com/Printarium/Printarium-Pack
[guide]: docs/guide/install.md#illustrated-guide
