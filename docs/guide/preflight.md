# Preflight and print conditions

[Example](#local-print-conditions) · [Checks](#reading-a-result) · [PDF/X-4](#pdfx-4) · [Measurements](#interpreting-measurements) · [Soft proofs](#soft-proofs)

Run a plan with the project, exports and data record intended for the final build. The [JSON result](cli.md#json-results-for-check-and-build) lists the selected files, measurements and checks. Compare the results with the requirements for the stock and print process you intend to use.

## Local print conditions

Save this example as `card.pf`. The solid background reaches the cut and can extend beyond it. The black disk stays within trim.

```pf
sheet = flat(size(80mm, 50mm))
ground = fill(sheet.region, spot("Lake Blue", "#12659A"))
dot = fill(disk(point(20mm, 25mm), 7mm), color.black())
emit card = [part(sheet, front = [draw.bleed(ground), dot])]
```

Save `press.pm` beside it. This export needs 3 mm of bleed on all sides and another 1 mm of space around the artwork.

```pm
entry Card "card.pf"
export pass from Card.card
  bleed 3mm
  margin 1mm
```

```sh
prtm build press.pm --out preflight --plan --json
prtm build press.pm --out preflight --json
```

Open `preflight/pass.pdf`. Its trim is 80 × 50 mm, the background covers 86 × 56 mm and the full page measures 88 × 58 mm. In `files[0].pages[0]`, `bleed.available_mm` is 3 and `inks` lists Black and Lake Blue.

## Reading a result

| Field | What to look for |
| --- | --- |
| `exports[]` | The entry and group, selected content, file format and mapping for each export |
| `files[]` | Relative path, role, export name and format. PDF/X-4 files include the output profile digest |
| `files[].pages[]` | Per-page trim, inks, resource placements, tile positions, variable fields, measurements and processing bindings |
| `checks[]` | Check `id`, `status`, `required` flag and the affected entry, part, side or export |
| `diagnostics[]` | Source location and reason for a failure |

A plan can report `pending` for an output PDF or a page awaiting a variable record. A successful check reports `passed`. A measurement without enough information reports `unverified`. Review these results even when the command succeeds. A required check must pass before publication. A failed build leaves the previous output in place.

### Check names

| Check | What it covers |
| --- | --- |
| `pdf` | Page content and page boxes, plus any selected technical layers and PDF/X-4 output intent |
| `separations` | Whether the artwork has identifiable printing plates |
| `bleed` | Coverage beyond trim or artwork confined to the interior. A positive `bleed` request requires verification |
| `safe` | Whether the corners of a variable code frame are inside a supported cut contour |
| `record` | Missing variable data in a plan |
| `variable` | A printed QR code decoded against its record |
| `source_tac` | Measurable process ink coverage in source artwork |
| `fit` | Assembly constraints on the selected design |

PF [surface checks](../pf/production.md#check-a-reserved-area) also appear under their own IDs. Put dimension requirements in PF and use `require` for numeric bounds. Use the reported measurements to evaluate limits such as minimum effective resolution or maximum combined ink coverage.

## PDF/X-4

Declare an ICC profile in PM and name it after `format x4` on each PDF/X-4 export. All pages and layers in one file use the same output condition. Select [processing layers](outputs.md#processing-steps) separately with `take` and `map`.

### Profile and digest

Place the CMYK profile in `profiles/` beside the project file. The profile path is relative to that file. To compare a local file with the profile used for a build, read its SHA-256 digest with one of these commands.

| System | Command |
| --- | --- |
| PowerShell | `(Get-FileHash -Algorithm SHA256 profiles/RSWOP.icm).Hash.ToLowerInvariant()` |
| macOS | `shasum -a 256 profiles/RSWOP.icm` |
| Linux | `sha256sum profiles/RSWOP.icm` |

This example uses the Windows SWOP profile `RSWOP.icm` from `%WINDIR%\System32\spool\drivers\color`. Save this project as `x4.pm` beside `card.pf`. For a different CMYK printer profile, change the filename. Use ICC v2 or v4 through 4.2, up to 8 MiB.

```pm
entry Card "card.pf"
profile press "profiles/RSWOP.icm"
export pass from Card.card
  take art cut
  format x4 press
  bleed 3mm
  margin 1mm
```

```sh
prtm build x4.pm --out x4 --json
```

Open `x4/pass.pdf` and compare `files[0].profile_sha256` with the local digest. The [PDF/X-4](https://www.iso.org/standard/55843.html) file uses PDF 1.6, TrimBox, BleedBox, document IDs and matching Info and XMP metadata. Its embedded output intent takes the printing condition from the ICC description, falling back to the profile key. Set `SOURCE_DATE_EPOCH` in Unix seconds for a fixed production timestamp. The default is the compiler build timestamp.

## Interpreting measurements

### Code clearance

Use [ticket.pf and record.json](../pf/production.md#two-ways-to-mark-a-code) to compare a plan without variable data and a complete build.

```sh
prtm build ticket.pf --out ticket --plan --json
prtm build ticket.pf --out ticket --record record.json --json
```

The 20 × 20 mm frame leaves 1 mm on all four sides of the 22 × 22 mm ticket. The plan checks the four transformed corners before it has a record. The build renders and decodes the QR code. `safe` can verify containment for a rectangle, disk or uniformly rounded rectangle. On more complex cuts the bounding box alone cannot prove containment. If your design needs a particular inset, compute the coordinates from that inset in PF and check that the frame fits.

### Effective resolution

A 600 px image placed at 50.8 mm has a resolution of 300 pixels per inch. Read `minimum_ppi` in `files[].pages[].placements[]`. Compare the calculated value with the minimum needed for the final size. Images inside PDF, Typst and SVG artwork fall outside that measurement.

### Page margin and bleed

| Box | How to use it |
| --- | --- |
| TrimBox | Register artwork and tooling to the finished graphic or the bounds of the unfolded part |
| BleedBox | Read the extent supplied for bleed. An intact imported page keeps its own bleed distances |
| MediaBox | Read the full page, including any extra space requested with `margin` |

Facing the reverse, x aligns with width − x relative to trim. A layered die reserves 3 mm around trim by default. An explicit margin keeps at least half the cut stroke visible beyond trim.

For a solid background, wrap the fill in [`draw.bleed`](../pf/graphics.md#bleed) and request `bleed 3mm` on the PM export. Compare `requested_mm` and `available_mm` in `files[].pages[].bleed`. The available amount is the smallest measured coverage across the sides. `interior_only` identifies artwork that stays inside the cut.

### Total area coverage

A 300% limit, for example, applies to the sum of cyan, magenta, yellow and black. For PF fills with horizontal and vertical edges, the sampler divides the page along those edges and sums the process inks at sample points. Read `source_tac` on each printed page.

| Field | Reading |
| --- | --- |
| `count`, `measured` | Total sample points and number of measurable points |
| `peak_percent`, `peak_mm` | Highest measured coverage and its location in millimeters |

Without measurable samples the peak and its location are `null`. `limit_percent` and `above` are `null` because the export has no limit. See the [ten-patch sample](../quality/print.md#separation-reference-values) for the values at individual points.

## Soft proofs

Save this sRGB sample as `swatch.pf` beside `x4.pm`.

```pf
stock = flat(size(60mm, 40mm))
swatch = fill(stock.region, rgb("#155444"))
emit patch = [part(stock, front = [swatch])]
```

Add the line `entry Swatch "swatch.pf"` at the top level of `x4.pm`. Select this entry and the `press` profile for the preview.

```sh
prtm build x4.pm --entry Swatch --view softproof --profile press --json
```

Open `review/softproof/Swatch/patch-front.png`. The preview converts sRGB through the destination profile and back to sRGB with relative colorimetric rendering. The result identifies the profile by its digest in `views[0].data.destination_sha256`. For spot colors and process inks, inspect the [separation previews](outputs.md#separation-previews).
