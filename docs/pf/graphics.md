# Artwork and typesetting

A side can combine PF paths, SVG illustrations, photographs and typeset text. Put the background first and draw later layers on top. All layers use the coordinates of the [flat part](physical.md), so a single image can span several panels.

| Source | Function | Placement |
| --- | --- | --- |
| [Photo](#photos-and-resolution) | `art.raster` | Set the physical size of the bitmap |
| [SVG illustration](#svg-illustrations) | `art.svg` | Keep the natural viewport or supply a size |
| [Typeset label or title](#single-page-fragments) | `art.typst` | Use a measured or fixed frame |
| [Typst document](#multipage-documents) or [PDF](#pdf-pages) | `art.pages` | Read pages in document order, each with its own trim |
| Drawing or blank page | `frame` or `art.frame` | Clip the layers to a fixed rectangle |

[Function signatures and fields](standard-library.md#art--external-graphics-and-typesetting) · [Layer order](#sides-and-layers) · [Bleed](#bleed) · [Alignment](#placement-and-metrics)

## Combining a photo with typeset text

This label is 58 mm wide and 20 mm high. The photo fills the label. Typst sets the title and quantity on a transparent page. The lower-left corners of the two layers coincide.

Save the entry as `label.pf`. Put a 1160 × 400 pixel RGB photo named `photo.png` and the [title.typ template](../../tests/fixtures/carton/title.typ) in the same directory. This example uses prtm with Typst support.

```pf
trim = size(58mm, 20mm)
photo = art.raster("photo.png", size = trim)
title = art.typst("title.typ"
  size = trim
  params = [param("name", "PINE"), param("pieces", "24")]
)
emit label = [part(flat(trim), front = [photo.layer, title.layer])]
```

```sh
prtm build label.pf --view artwork
prtm build label.pf --json
```

Open the artwork PDF and select the text. The title reads PINE in the Pine Green spot ink. The quantity reads 6 × 4 = 24 in process Black. In the second command’s output, find the raster in `files[].pages[].placements`. At 58 × 20 mm, `minimum_ppi` is 508.

Placing the photo directly in PF retains its pixels and embedded ICC profile. See [how Typst handles image profiles](../quality/upstream.md#typst-replaces-image-icc-profiles). To produce individual ink plates, first [separate the RGB image](color.md#supported-separations).

## Sides and layers

### Front and reverse

Lay out each side as a reader would see it. The flat layout has a fixed origin, with positive X to the right and positive Y upward. The sheet may extend into negative coordinates. On export, the same page translation applies to both the structure and the artwork.

For a reverse proof, Printarium reflects the sheet contour, hole positions, and structural lines once. The reverse artwork reads normally. Place a photo that spans a fold once on the whole side. Each folded face samples that same image.

The artwork view retains bleed beyond the sheet. When clipping to the material, holes remove area while creases and zero-width slits leave the area unchanged. Put printed layers on `front` or `reverse`. Specify varnish and adhesive with separate [masks](production.md).

### Paths

`draw.path` starts at a point and follows straight lines, cubic Bézier curves, or circular arcs. PF preserves arcs in the source geometry. Other freeform curves can be fitted piecewise to the required accuracy.

- An arc is defined by the current point, center, endpoint, and direction. Both endpoints lie at the same positive radius. The default direction is counterclockwise. Coincident endpoints describe a full circle.
- With `closed = true`, the path returns to the start. If the endpoints already coincide, only the closure flag changes.
- A region consists of a closed outer contour and any closed holes. Fills and clips use the even-odd rule. Each boundary crossing toggles between inside and outside.

### Layer operations

The `front` and `reverse` arrays each draw from bottom to top. You can apply more than one operation to a layer. For example, clip a photo to its frame and transform the result to move both the photo and the clip. See the [drawing functions](standard-library.md#draw--paths-and-layers) for parameters and defaults.

| Operation | Effect |
| --- | --- |
| fill | Fills a region with the specified color |
| knockout | Clears the main artwork inks in a region at this point in drawing order |
| stroke | Centers a positive-width stroke on a path with butt caps and round joins. The stroke takes shape before any transform. |
| clip | Intersects the clipping region with the current visible extent of the enclosed layer |
| group | Composites the layers in the group, then applies opacity once to the result. Ordinary artwork uses source-over compositing. |
| transform | Applies an invertible affine transform to the layer and its clipping path together |

### Bleed

Wrap the background in `draw.bleed` to allow it to extend past the trim. Set the distance in a [PM export](../guide/projects.md). Save this entry as `bleed.pf`.

```pf
sheet = flat(size(80mm, 50mm))
ground = fill(sheet.region, spot("Signal Red", "#F1371B"))
dot = fill(disk(point(20mm, 25mm), 7mm), color.black())
emit label = [part(sheet, front = [draw.bleed(ground), dot])]
```

Save the following project as `bleed.pm`.

```pm
entry Card "bleed.pf"
export label from Card.label
  bleed 3mm
```

Run `prtm build bleed.pm --json`. The red background measures 86 × 56 mm. The trim stays at 80 × 50 mm, with the center of the disk 20 mm from its left edge.

| Change | Result |
| --- | --- |
| `bleed 0mm` | Keep the supplied artwork without extending it |
| `margin 3mm` alone | Add space outside the artwork. A larger page supplies no extra ink |
| `draw.clip(sheet.region, draw.bleed(ground))` | The clip blocks extension. A positive bleed request fails |
| `draw.bleed(ground, id = "base")` | Give the marked fill a local ID |

To authorize extension on only the left edge, define `left = path(point(0mm, 0mm), [line(point(0mm, 50mm))])`. Replace `draw.bleed(ground)` with `draw.bleed(ground, edges = [left])`. In this example the build now fails because `bleed 3mm` requires coverage on all four sides and the supplied fill only reaches trim on the other three.

A selected segment must follow one whole rectangle side in either direction. Select each side at most once. On a curved cut, select the complete contour.

| Coverage check | Limits |
| --- | --- |
| Automatic extension | One face without holes. Use an axis-aligned rectangle, a disk drawn as one arc, or a rectangle with four equal quarter-circle corners. The fill must cover the cut with solid ink and overprint off. Keep the marked fill outside clips, transforms and groups with opacity below 1. |
| Supplied bleed | A solid rectangle covering the cut bounds or an exact outward offset can satisfy the rule without `draw.bleed`. A 4 mm overhang stays at 4 mm when the rule requests 3 mm. Image bounds alone cannot prove ink coverage. |
| Subsequent layers | A knockout or other layer that may interrupt coverage invalidates the earlier measurement. Clip foreground layers to the exact cut or keep them strictly inside a rectangular trim. |

In `files[].pages[].bleed`, `requested_mm` gives the target for the export. `available_mm` gives the smallest measured coverage across all sides. For artwork strictly inside a rectangular trim, `interior_only` can be true and no extension is needed.

## Placement and metrics

The local origin of a `Graphic` is the lower-left trim corner. `g.size` is the pair `(g.width, g.height)`. Use `g.layer` to place the graphic on a larger sheet. Use `emit [g]` to print it at its own size.

| Reference | Alignment |
| --- | --- |
| Trim | The lower-left corner is the origin. The center is `(g.width / 2, g.height / 2)` |
| Visible pixels | When `g.has_ink` is true, `g.ink_min` and `g.ink_max` give the lower-left and upper-right corners of the visible bitmap bounds |
| Text baseline | When `g.has_baseline` is true, `g.baseline` is the height above the bottom of the frame |

Bitmap bounds enclose all pixels with alpha greater than zero, including white pixels. The bounds round outward to whole nanometers. An image without alpha uses its full extent. A fully transparent image has no visible pixels.

Test the corresponding flag before reading ink bounds or a baseline. A false flag means the metric is unavailable.

### Translation, scaling, and rotation

For ordinary placement, use the [alignment module](../../library/README.md#alignment). `align.fit` shows the full graphic. `align.cover` fills the box and crops at its edges. Both center the trim and preserve proportions.

For a custom transform, `draw.transform` takes a matrix `(a, b, c, d, tx, ty)` that maps `(x, y)` to `(ax + cy + tx, bx + dy + ty)`. Nested transforms apply from the inside out.

To align a local point p with a point q on the sheet, apply the rotation and scale A, then translate by q − A·p. For example, moving a text baseline from 2 mm to 18 mm requires a 16 mm upward translation. To place the left edge at 7 mm as well, use `draw.transform(g.layer, (1.0, 0.0, 0.0, 1.0, 7mm, 18mm - g.baseline))`.

For a graphic of width w and height h in a target box of width W and height H, choose the smaller of W/w and H/h to fit, or the larger to cover. With scale s, the offset from the lower-left corner is ((W − sw)/2, (H − sh)/2).

## Typst layout

### Single-page fragments

`art.typst` sets one UTF-8 `.typ` fragment on a transparent page with no margins or bleed. In the label, `name` and `pieces` reach `sys.inputs` as strings. The template converts `pieces` to an integer for the formula.

Supply `size` for a fixed frame. PF can then use the dimensions before typesetting the content. Omit `size` to let Typst measure the content. Metrics and PDF come from the same layout, which PF reuses when a layer moves.

| Metric | Calculation |
| --- | --- |
| Length | Both PF and Typst use 1 pt = 1/72 inch. Multiply nanometers by 72 / 25,400,000 to get points. The conversion back rounds once, with ties to even. |
| Fixed box | The requested dimensions are preserved. Raw and effective PDF page boxes are checked against the layout on each axis with a rounding tolerance of 0.002 mm. |
| Baseline | If the only horizontal line of text has its baseline a distance b from the top after nested translations, its baseline height is height − b. Multiple lines have no single baseline. |

Fragments use the [bundled fonts](../../licenses/README.md) Libertinus Serif Regular and Bold and New Computer Modern Math Regular. List all additional files in `inputs`, including transitive imports. Typst resolves references relative to the file containing each reference.

Typesetting uses the declared files and selected fonts. System fonts, global packages, clocks, networking and plug-ins are unavailable. A fragment must fit one page with positive dimensions. Missing glyphs, missing fonts, failure to converge and definite overflow produce diagnostics. Use the proof view to inspect rotated, skewed or clipped text.

### Multipage documents

Use `art.pages` for a complete Typst document. The document controls page size, margins and bleed. Save these two pages as `book.typ`.

```typst
#set page(width: 70mm, height: 100mm, margin: 8mm, bleed: 3mm)
#set text(fill: cmyk(0%, 0%, 0%, 100%))
One
#pagebreak()
Two
```

Save `emit body = art.pages("book.typ")` as `book.pf`. Run `prtm build book.pf` with Typst support. Both pages measure 70 × 100 mm at trim with 3 mm of bleed. A Typst `#outline()` prints its entries and page numbers without jump links. For extra inputs or fonts, [declare the document](../guide/projects.md#shared-typst-documents) in `Printarium.pm` and run `prtm build`.

To insert a blank page between the two, replace `book.pf` with this entry.

```pf
pages = art.pages("book.typ")
empty = frame(pages[0].size, [])
emit body = [pages[0], empty, pages[1]]
```

Run `prtm build book.pf --json`. The three output pages read One, blank, Two. An empty frame occupies a page. An empty output group such as `emit pages[0..0]` fails at evaluation.

`len(pages)` counts the two source pages. PF indices start at zero, so `pages[1]` selects the second. In `files[].pages[].placements` on the third output page, `source` is `book.typ` and `source_page` is 2. The `matrix_mm` field describes placement on the printed side.

## Import and preflight

### SVG illustrations

`art.svg` reads static UTF-8 SVG. Supported features include basic shapes, paths, affine transforms, solid fills and strokes, transparent groups, and local clipPath references. Styles can use element attributes or inline style. Convert lettering to outlines before import.

An explicit `size` sets the root viewport dimensions. For natural sizing, give the root width and height in `mm`, `cm`, `in`, `pt` or `pc`. Printarium applies `viewBox` and `preserveAspectRatio`, then flips Y to match the printed side.

Use self-contained vector geometry. Expand `use` references, convert external styles to inline styles and place photos separately. The importer excludes stylesheets, gradients, filters, `image`, `use`, DTDs, scripts and external links.

### PDF pages

Both the base and full builds accept `art.pages("book.pdf")`. Each page has three rectangles. The first point is the lower-left corner and the second is the upper-right corner. Printarium applies UserUnit and page rotation before reporting these coordinates.

| PF field | PDF source |
| --- | --- |
| `g.trim` | TrimBox, translated to `((0mm, 0mm), g.size)` |
| `g.bounds` | Intersection of CropBox and MediaBox |
| `g.bleed` | BleedBox, including the trim |

An absent CropBox uses MediaBox. TrimBox and BleedBox default to the visible bounds and are clipped to them. BleedBox must contain TrimBox. For a 148 × 210 mm page with 3 mm of bleed, `g.bleed` is approximately `((-3mm, -3mm), (151mm, 213mm))`. Reuse `g.size` to match the dimensions stored in the PDF. Emit the page directly to retain its bleed. Use `art.frame(g.size, [g.layer])` to crop it to trim.

The selected page and drawing resources are embedded as a Form XObject, retaining source color spaces, tint transforms, and transparency groups. Fonts used by the page must be embedded. Flatten annotations into the page content before import. Encryption, active content, interactive forms, attachments, and optional layers are outside the static page subset.

### Photos and resolution

`art.raster` places a static grayscale or RGB image at the physical dimensions in `size`. PNG supports palette expansion, transparency and 16-bit samples. JPEG supports single-frame 8-bit grayscale or RGB. Apply EXIF orientation to the pixels before placing the photo. An embedded ICC profile must match the pixel channels.

| Resource | Limit per image |
| --- | --- |
| Input file | 128 MiB |
| Embedded ICC profile | 8 MiB |
| Width or height | 32,768 pixels |
| Total pixels | 40 million |
| Decoded image | 256 MiB |

A PNG can carry either an ICC profile or an sRGB tag. The supported subset excludes cICP and HDR descriptions. Without a source ICC profile or an explicit sRGB tag, preflight records the source interpretation as unknown.

Each placement of a photo has its own minimum effective PPI. Let A be the complete linear transform from pixels to millimeters on the sheet. The minimum effective PPI is 25.4 / σₘₐₓ(A), where the denominator is the largest singular value. Clipping changes only the visible area.

A 600 × 300 pixel image at 25.4 × 12.7 mm has a resolution of 600 PPI. Doubling both dimensions lowers this to 300 PPI. Stretching only the height to 25.4 mm leaves the horizontal resolution at 600 PPI, but the report records the lower value of 300 PPI.

Read `minimum_ppi` in `files[].pages[].placements` for each placed bitmap. Compare that value with the resolution needed at print size. Inspect images nested in SVG, PDF or Typst separately.

## SVG export

`--view svg` produces an artwork file for each side. It supports PF paths in sRGB, transforms, clips, transparent groups, the SVG subset above, and PNGs with an explicit sRGB chunk. PDF pages, Typst, other bitmaps, Lab, individual plate values, knockout to bare stock, overprint, and separate finish masks require a format that preserves those features.

An exported SVG can embed a PNG with `image` or reuse an asset with `use`. To import it through `art.svg`, prepare the [self-contained vector geometry](#svg-illustrations) first.
