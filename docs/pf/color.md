# Color and separations

The [folding card](../../README.md#your-first-folding-card) uses Black and Lake Blue on separate panels. This example puts the same inks on top of each other. Open the blue plate to see the difference between knockout and overprint.

[Specify a color](#two-ways-to-specify-color) · [Identify an ink](#ink-identity) · [Compare plate values](#which-plates-change) · [Build a print PDF](#print-pdfs) · [Read the plates](#individual-plates)

## Two ways to specify color

### Appearance

`color.rgb("#155444")` specifies an sRGB color. Another example, `color.lab(42.0, -32.0, 18.0)`, uses CIELAB with a D50 white point and the 2° standard observer.

Both forms preserve the original color space and components. Producing ink values for a specific press requires a destination print condition and a separation transform. In PF, L∗ ranges from 0 to 100, and a∗ and b∗ are finite reals. Native PDF output supports a∗ and b∗ from −128 to 127.

### Inks and tints

`color.ink` names a printing ink. `color.tint` gives the tint on each plate as a number from 0 to 1. List each ink once in a drawing operation. Several inks can share one array. `color.black()` writes solid process Black alone.

**Example.** Save this as `overprint.pf`. Both squares print in solid Black. The left square knocks out the blue background. The right square overprints it.

```pf
blank = paper.flat((80mm, 50mm))
blue = color.ink("Lake Blue", color.rgb("#12659A"))
background = color.tint([(blue, 0.6)])
left = paper.rect((10mm, 15mm), (20mm, 20mm))
right = paper.rect((50mm, 15mm), (20mm, 20mm))
emit squares = [part(blank, front = [
  draw.fill(blank.region, background),
  draw.fill(left, color.black()),
  draw.fill(right, color.black(), overprint = true),
])]
```

Run `prtm build overprint.pf --view plates`. On the Black plate, both squares are solid. On the Lake Blue plate, the left square is white and the right square has the same 60% tint as the background. See [reading a plate](#reading-a-plate).

## Ink identity

The four process ink names are Cyan, Magenta, Yellow, and Black. Names are case-sensitive. Other names identify spot inks, each with an sRGB or Lab alternate for the solid ink. The tables below use K for Black.

Names match the exact sequence of decoded Unicode characters. A valid name has at least one character and starts and ends with a non-whitespace character. Internal spaces are allowed. Control characters and the PDF names All and None are reserved.

### An ink used across multiple files

All artwork on one side shares one ink table. Compatible definitions with the same name merge onto a single plate. When definitions conflict, the diagnostic identifies the ink and both sources. Two inks that look identical on screen can have distinct names and plates.

The [carton artwork](../../tests/fixtures/carton/flat.pf) and [Typst title](../../tests/fixtures/carton/title.typ) both use #155444 as the solid alternate for Pine Green. Printarium also compares the alternate color space and the tint transform from zero to solid. The same green in the adjacent SVG denotes an sRGB appearance only.

For a single PF spot ink, the alternate color interpolates linearly with tint. The endpoints are reference white, (1, 1, 1) in sRGB or (100, 0, 0) in Lab, and the solid alternate. A single-ink PDF definition can share the PF plate once linearity and component precision are verified.

When several inks share one tint transform, PDF preserves the original component order, domain, and joint response. Individual alternates alone cannot describe the opacity or spectral response of an ink mixture.

### Bare stock, white, and white ink

| Expression | Effect on the printed side |
| --- | --- |
| `draw.knockout(area)` | Clears the main print's inks in the covered area, like a fill with `color.tint([])` |
| `color.rgb("#FFFFFF")` | Requests the appearance of sRGB white |
| `color.ink("Opaque White", color.rgb("#FFFFFF"))` | Names a white ink for a tint or a separate ink pass |

A knockout leaves any earlier physical pass in place. A physical hole in the sheet comes from the [material contours](physical.md).

## Which plates change

Fills and strokes knock out by default. For a color made from ink tints, use `overprint = true` to retain the unlisted plates. Both modes replace each listed plate with the given tint.

| Operation in the example | Black | Lake Blue |
| --- | ---: | ---: |
| Background | 0% | 60% |
| Left square, knockout | 100% | 0% |
| Right square, overprint | 100% | 60% |

A zero tint explicitly clears that plate. An empty list with overprint leaves all underlying plates intact.

Each row starts with the same background of 80% cyan and 30% magenta, with yellow and black at zero. The sample point lies fully inside the shape.

| Components written | Mode | C | M | Y | K |
| --- | --- | ---: | ---: | ---: | ---: |
| K = 1 | Overprint | 80% | 30% | 0 | 100% |
| C = 0, K = 1 | Overprint | 0 | 30% | 0 | 100% |
| K = 1 | Knockout | 0 | 0 | 0 | 100% |

### Tint and opacity

A tint writes a plate value directly. Opacity controls how much a group of drawing operations affects the background. Let b be the initial value on one plate and F(b) the result after drawing the layers of the group in order. For group opacity a, the final value is (1 − a) × b + a × F(b).

Starting from 80%, writing a 50% tint gives 50%. Drawing two solid layers inside a group at 50% opacity gives 90%. Group opacity applies once. Empty groups, fully transparent groups, and shapes outside the clip leave the background intact.

## Ink, finishes, and assets

### Printing and finishing

The layers in `front` and `reverse` specify the main print on each side. Process inks, spot inks and white ink interact in drawing order within that print. Use `finish.ink` for a separate ink pass above or below it.

Specify the extent of a finish directly. For example, `finish.cover("glue", finish.solid(tab))` covers the whole tab. With `finish.level(tab, 0.5)` the mask has 50% coverage. Each [mark](production.md) can have a local ID. If a technical spot collides with an artwork ink name in the same PDF, give that spot its own name in PM.

### Imported artwork

| Source | Color information |
| --- | --- |
| Typst or PDF | Retains source color spaces, embedded ICC profiles, device values, spot inks, overprint, and transparency groups on the selected page. Separation and DeviceN retain component order, alternate space, and tint transform. |
| SVG | Interprets ordinary hexadecimal colors as sRGB |
| Directly placed bitmap | Preserves source pixels, ICC profile, and transparency. A mismatch between the profile and pixel channels raises an error. The interpretation is unknown when reliable color tags are absent. |

An output intent in an imported file describes its original print condition. Output options select the destination ICC profile for this job separately. See [combining a photo with typeset text](graphics.md#combining-a-photo-with-typeset-text).

## Print PDFs

A print PDF preserves source colors, text, vectors and images. Save this example as `press.pm` beside `overprint.pf`. It exports the same artwork alone and with a cut contour.

```pm
entry Sample "overprint.pf"
export squares from Sample.squares
export with-cut from Sample.squares
  take art cut
  map cut layer "Cut" spot "CutContour" process "Structural.Cutting"
```

```sh
prtm build press.pm --out review/colors --json
```

In `files[].pages[]`, compare `inks` and `bindings`. Both files retain Black and Lake Blue. Only `with-cut.pdf` adds the Cut layer and its technical spot. The technical spot needs a name distinct from the artwork inks. To record a destination print condition, declare a CMYK profile in [PM](../guide/projects.md) and select `format x4` with that profile’s key. RGB and Lab graphics keep their source components.

### Sampling total area coverage

The `files[].pages[].source_tac` field reports the process ink coverage that can be determined in the source design. Each sample sums cyan, magenta, yellow, and black tints as percentages. For example, 80%, 30%, 0%, and 100% give a total area coverage of 210%.

The sampler works on native PF fills and clips with horizontal and vertical edges. It divides the area at the vertex coordinates and samples each cell center. A spot ink such as Lake Blue contributes nothing to the CMYK sum. The two squares above have a process peak of 100%, all on Black.

The report gives the peak, its location and the number of measurable samples. An appearance color awaiting separation has no known process coverage. Check the measured values and any areas of unknown coverage against the intended print condition before sending the file.

## Individual plates

Run this command beside `overprint.pf`.

```sh
prtm build overprint.pf --view plates --json
```

For each side, Printarium produces a grayscale vector PDF and a PNG for each ink in the main print, plus a composite preview. Separate ink passes and finishes have their own [coverage masks](production.md).

### Reading a plate

Tint t corresponds to grayscale 1 − t. Black represents solid ink and white represents no ink. Plate selection follows the drawing operations. A component that is always zero produces no plate. A shape completely hidden by another layer or clipped away can leave a blank plate.

For the example, sample the centers of the two squares at (20, 25) mm and (60, 25) mm. On the Lake Blue plate, their grayscale values are 1.0 and 0.4. Both read 0 on the Black plate.

### Supported separations

| Source | How to prepare the plates |
| --- | --- |
| PF artwork | Use named tints. The plates preserve knockout, overprint, group opacity, strokes, clips and transforms |
| Typst and imported PDF | Use DeviceGray, DeviceCMYK, Separation or DeviceN. Grayscale uses Black alone. Spot inks need a defined solid alternate. Text retains fonts and glyph positions |
| RGB or Lab artwork, SVG and bitmaps | Separate the colors into ink values before requesting plates |

For imported PDFs, resolve overprint, patterns, special blend modes and complex tint transforms before separation. The [reference patches](../quality/print.md#separation-reference-values) give values for checking CMYK and spot plates.

### Composite preview

A composite preview combines the corresponding grayscale plates. Process inks use ideal cyan, magenta, yellow, and black. Spot inks use their alternate display colors. Each plate interpolates between white and its solid color according to tint. The composite multiplies the results component by component.

Use the composite to check positioning and knockouts. To see white ink on a white background, open its grayscale plate.

Preview dimensions round up at 10 pixels/mm, capped at 8,192 pixels per axis and four million pixels per image. Each side supports up to 32 plates. Plates and composites share a 64 million pixel budget per entry. Downsampling affects the previews. Vector plates keep the original dimensions.
