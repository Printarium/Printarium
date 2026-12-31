# Build outputs

[Command line](cli.md) · [Export fields](projects.md#preferences) · [Preflight](preflight.md) · [Review views](#review-paths)

## Delivery

Save the following as `kit.pf`. The first card has two printed sides, the second has one. The inserts include a deliberately blank middle page.

<!-- example outputs/kit.pf -->

```pf
panel = size(80mm, 50mm)
stock = flat(panel)
left = fill(disk(point(20mm, 25mm), 7mm), color.black())
right = fill(disk(point(60mm, 25mm), 7mm), color.black())

emit cards = [
  instance("first", part(stock, front = [left], reverse = [right]))
  instance("second", part(stock, front = [left, right]))
]
emit inserts = [
  frame(panel, [left])
  frame(panel, [])
  frame(panel, [right])
]
```

Save `Printarium.pm` beside it.

<!-- example outputs/Printarium.pm -->

```pm
entry Run "kit.pf"

export cards from Run.cards

export inserts from Run.inserts

export outlines from Run.cards
  take cut
  files item

export combined from Run.cards
  take art cut
  map cut layer "Outer cut" spot "CutContour"
```

Run the project commands.

```sh
prtm check
prtm build --plan --json
prtm build
```

Each page measures 80 × 50 mm at trim.

| Page | `cards.pdf` | `inserts.pdf` | `combined.pdf` |
| --- | --- | --- | --- |
| 1 | First front, left dot | Left dot | First front with cut |
| 2 | First reverse, right dot | Blank | First reverse |
| 3 | Second front, both dots | Right dot | Second front with cut |

The two independent line files are `outlines/first.pdf` and `outlines/second.pdf`. Use the item key and side to align them with the artwork. File generation preserves the placement of each mark. A missing mark does not cause the next item to fill its position.

## Groups and filenames

| Export | Path under the output root |
| --- | --- |
| `files group`, the default | `<export>.pdf` |
| `files item` | `<export>/<item>.pdf` |
| `format glb` | `<export>.glb` |

Export and item names are [portable filename components](projects.md#portable-filenames). Unicode letters and underscores are preserved. Give items stable keys with `instance`. Anonymous items in named groups receive generated keys such as `inserts-002`. When one export is enough for several uses, keep that export once. Repeating the same selection under two export names produces two independent paths.

With no explicit exports, each graphic group produces one PDF. Material groups produce independent artwork and technical files, split by item when the group has multiple items. The artwork export uses the group name. The technical export adds `-marks`. Multiple entries add the entry name and a hyphen before the group name. Empty outputs are omitted. For a printed rectangle without tracks the trim box is sufficient for the automatic export. Select `take cut` explicitly to request its line.

For the example above, `prtm build kit.pf --out standalone` produces the following files.

```text
standalone/
  cards/
    first.pdf
    second.pdf
  inserts.pdf
```

## Processing steps

In `combined.pdf`, switch off `Artwork` to inspect the cut. The viewer layer is named `Outer cut`, the technical spot is `CutContour`, and the processing step is `Structural.Cutting`. The two dedicated outline files use the same type of encoding.

Layers, spot names and process categories are independent. Each PDF mark has a processing group and an optional subtype in `GTS_Metadata`. The [ISO 19593-1](https://www.iso.org/standard/90532.html) writer checks supported names, selected geometry, grouping, spot conflicts and overprint state. The readback checks cover these implemented properties. A separate standards preflight may be needed for a particular exchange agreement.

`files[].pages[].bindings` records each selected mark, including the original operation where applicable. Repeated compatible marks can share a layer and spot. A technical spot cannot conflict with a printing ink, `All`, `None`, a process ink or an incompatible technical spot. Reserve `Artwork` for the artwork layer.

A material cut follows the first printed side in a combined file. The cut is reflected once if only the reverse is printed. A face-specific mark belongs to that side. Technical marks retain the material trim frame even when they occupy a small corner. The encoder reserves 3 mm around trim for tool lines by default. An explicit `margin` changes that extra space, with enough clearance kept for the stroke.

### Process reference

| PF mark kind | Processing step |
| --- | --- |
| `cut`, including material slits | `Structural.Cutting` |
| `crease`, `fold` | `Structural.Creasing`, `Structural.Folding` respectively |
| `perforate`, `perforation`, `perf` | `Structural.Perforating` |
| `kisscut`, `kiss-cut` | `Structural.PartialCutting` |
| `glue`, `foil` | `Structural.Gluing`, `Structural.FoilStamping` respectively |
| `emboss`, `deboss` | `Structural.Embossing`, `Structural.Debossing` respectively |
| `white`, `varnish`, `primer` | `White`, `Varnish`, `Primer` respectively |
| `ink` with ink named White | `White` |
| `qr` | `Positions.CodingMarking` |

The material contour incorporates every `slit`. Use `take cut` to include these openings. They have no separate `slit` selector or mapping.

The table below lists additional process names. Join the group and type with a period, as in `process "Positions.Barcode"`. Use a standalone group by itself.

| Group | Additional types or names |
| --- | --- |
| `Structural` | `Drilling`, `ReversePartialCutting`, `ReverseCreasing`, `CuttingCreasing`, `ReverseCuttingCreasing`, `PartialCuttingCreasing`, `ReversePartialCuttingCreasing`, `ColdFoilStamping`, `Bleed`, `VarnishFree`, `InkFree`, `InkVarnishFree`, `Punching`, `Stapling` |
| `Positions` | `Hologram`, `Barcode`, `ContentArea`, `Imprinting`, `StationInfo`, `PlateStamping`, `OverstepArea` |
| `PlateMaking` | `Cutting`, `Bleed`, `NoMark` |
| Standalone | `Braille`, `Dimensions`, `Legend` |

Use line types for paths, `White`, `Varnish`, `Primer` and `Structural.Gluing` for areas, and `Positions` for coding frames. A frame retains its field, position and angle without drawing a sample code. A `PlateMaking` mapping can include a `colorant`.

For a custom coverage kind such as `scratch`, select `take scratch` with `format mask-pdf` to export its coverage. Black means full coverage. Use a `map` with an explicit process only when that category describes the actual mark. A PDF processing layer requires a supported mapping. Choose [PDF/X-4](preflight.md#pdfx-4) separately with `format x4 PROFILE`.

## Review paths

Run `prtm build --entry Run --view proof` to inspect source artwork. The default directory is `review/proof/Run/`. Look for `first-front.pdf`, `first-reverse.pdf` and `first-tool.pdf`. The blank graphic has its own `inserts-002-front.pdf`.

To inspect the actual PDF pages after mapping and encoding, run `prtm build --export combined --view proof --out pages`. Open `pages/combined-001.png` through `pages/combined-003.png`. These are screen renderings of the final PDF. Use separations and preflight to check print behavior.

For one selected entry, `--out` names the review directory itself. For multiple entries the default path is `review/<view>/ALL/<entry>/`. With `--out`, each entry gets a subdirectory. Review path keys retain ASCII letters, digits and hyphens. Other UTF-8 bytes become `~HH`.

| View | Contents |
| --- | --- |
| `proof` | Trimmed artwork, cut and crease overlays, tool PDFs and process masks |
| `artwork` | Artwork in its source colors per side, plus independent masks |
| `tool` | Structural PDFs with independently visible line groups |
| `plates` | Individual ink PDFs, grayscale PNGs and composite previews |
| `softproof` | Profile simulation with `--profile KEY` of supported sRGB artwork |
| `model` | Textured `model.glb` in the specified pose |
| `textures` | Front, reverse and process maps |
| `svg` | Artwork in the supported SVG subset |

Only physical parts appear in `model`, `tool` and `textures`.

## Separation previews

Run `prtm build --view plates --json` in the kit project. Match [ink names](../pf/color.md) exactly in `views[].data.sides[].plates`. The `pdf` and `png` fields are relative to the view prefix. Black represents full ink. White represents an empty plate. Composite previews use approximate display colors. Preview resolution scales with the number of sides and plates. Process masks remain independent of the main ink plates.

## SVG and PDF

SVG supports sRGB paths and PNGs explicitly tagged as sRGB. For spot inks, overprinting, typeset text or separate finish masks, use PDF to preserve those print properties.

## Textures and models

The textures view samples each sheet's bounding box at 10 px/mm, rounding pixel dimensions up. The first image row is at the top. Pixels outside the sheet and inside holes are transparent. Front artwork, reverse artwork and grayscale finish maps are separate files. The physical dimensions appear in `views[].data.atlases`.

The model uses the same atlas coordinates. Each part has one node. Positions are in meters, and the material thickness determines the depth of cut edges. The textures view supplies the separate finish maps.

| GLB field | Meaning |
| --- | --- |
| asset.extras.zeroThickness | True when every part has zero thickness |
| Node extras.thicknessMm | Material thickness in millimeters |
| Primitive extras | The sheet, face and side fields identify the part's index in emit, its face and the surface (front, reverse or edge) |

## Publishing and replacing files

Inspect `changes` in the plan before publishing. The publisher verifies paths, names, existing files and package ownership. Preserve any manual edits and choose a separate `--out` for experiments, alternate PM files or a subset of exports. Supply a revised PDF as an input to `art.pages` and export the updated design.

A private `.prtm/` beside the output holds fingerprints, a lock, staging data and a recovery journal. The publisher reads back files before switching directories. Use `--out edition.zip` for a single archive.
