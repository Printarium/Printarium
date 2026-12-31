# PF modules

Start a module name with `std.` to use the copy bundled with prtm. Both `import std.layout.align` and `from std.layout import align` let you call `align.fit`. To call `fit` directly, write `from std.layout.align import fit`. See [Imports](../docs/pf/language.md#imports) for aliases and local modules.

| Task | Module source | Reference |
| --- | --- | --- |
| Center, fit or crop a graphic | [std.layout.align](layout/align.pf) | [Alignment](#alignment) |
| Place items in rows and columns | [std.imposition.grid](imposition/grid.pf) | [Grids and duplex sheets](#grids-and-duplex-sheets) |
| Turn backs and pair sides | [std.imposition.duplex](imposition/duplex.pf) | [Grids and duplex sheets](#grids-and-duplex-sheets) |
| Arrange booklet pages in nested sheets | [std.binding.saddle](binding/saddle.pf) | [Saddle stitch](#saddle-stitch) |
| Size a spine and lay out a cover | [std.binding.perfect](binding/perfect.pf) | [Perfect binding](#perfect-binding) |
| Fold a rectangular sleeve | [std.packaging.sleeve](packaging/sleeve.pf) | [Sleeves and placement](#sleeves-and-placement) |
| Place parts in an assembly | [std.layout.pose](layout/pose.pf) | [Sleeves and placement](#sleeves-and-placement) |

Short functions such as `frame`, `rect` and `fill` come from the [prelude](prelude.pf) and need no import. The signatures below use the aliases from the examples. All parameters are required. See the [standard library](../docs/pf/standard-library.md#type-aliases) for the types.

Each example is a complete entry. Save one as `main.pf` and run `prtm build main.pf`. To change a function, copy the linked source file beside the entry and use a local import such as `import grid`. Imports inside the copy can still use `std.`.

## Alignment

```text
align.center(g: Graphic, at: Point, size: Size): Layer
align.fit(g: Graphic, at: Point, size: Size): Layer
align.cover(g: Graphic, at: Point, size: Size): Layer
align.matrix(g: Graphic, at: Point, size: Size, scale: Real): Matrix
```

`at` is the lower-left corner of the target rectangle. `size` gives its width and height. Each function aligns the center of the graphic’s trim with the center of that rectangle.

| Function | Scale and clipping |
| --- | --- |
| `center` | Keep the original size |
| `fit` | Use the largest uniform scale that keeps the whole trim inside the rectangle |
| `cover` | Use the smallest uniform scale that fills the rectangle, then clip to its edges |
| `matrix` | Return a transform at the supplied scale. Apply it to a layer with `draw.transform` |

**Example.** Fit a 20 mm disk to a 50 × 30 mm card. The disk grows to 30 mm and leaves 10 mm on each side. Change `fit` to `cover` to enlarge the disk to 50 mm and crop the top and bottom.

```pf
from std.layout import align

mark = frame(size(20mm, 20mm), [
  fill(disk(point(10mm, 10mm), 10mm), color.black())
])
trim = size(50mm, 30mm)
emit card = [frame(trim, [align.fit(mark, point(0mm, 0mm), trim)])]
```

## Grids and duplex sheets

```text
grid.cell(items: [Graphic]): Size
grid.place(items: [Graphic], cols: Int, gap: Size): Graphic

duplex.turn(pages: [Graphic], cols: Int): [Graphic]
duplex.pair(pages: [Graphic]): [Part]
```

Give `grid.cell` and `grid.place` a nonempty array. The cell uses the largest width and the largest height in the array. The two measurements can come from different items. Use a positive column count. The two lengths in `gap` give the space between columns and between rows.

`grid.place` starts at the top left, centers each item in its cell and clips to the cell edges. A short final row leaves its remaining cells empty. For matching fronts and backs, use the same cell dimensions, column count and gaps on both sides.

`duplex.turn` arranges backs for a turn about the vertical edge. It fills a short final row with blank frames, then reverses each row. Text stays upright. `duplex.pair` treats consecutive graphics as front and reverse. It centers both sides on a blank large enough for the pair. An odd final page gets a part with no reverse artwork.

**Example.** Place five 30 × 20 mm labels in three columns with 2 mm gaps. Both sides measure 94 × 42 mm. Count the dots to check the turn. The front’s last row reads `4, 5, blank`. The reverse reads `blank, 5, 4`.

```pf
from std.imposition import grid, duplex

labels = for n in 1..6
  dots = for i in 0..n
    fill(disk(point(5mm + i * 5mm, 10mm), 1mm), color.black())
  frame(size(30mm, 20mm), dots)
gap = size(2mm, 2mm)
front = grid.place(labels, 3, gap)
back = grid.place(duplex.turn(labels, 3), 3, gap)
emit sheet = duplex.pair([front, back])
```

For artwork with local marks such as a varnish mask or code position, use [tiles](../docs/pf/standard-library.md#placing-a-tile) to move both sides and the marks together. A grid of graphics carries artwork only.

For different front and back artwork, build the [six-label example](examples/labels.pf) from the repository root.

```sh
prtm build library/examples/labels.pf
```

The two pages of `labels.pdf` measure 132 × 116 mm. The front’s first row reads `1, 2` and the reverse reads `2, 1`. Set `cols` to 3 for a 200 × 76 mm sheet.

## Saddle stitch

```text
saddle.pad(pages: [Graphic]): [Graphic]
saddle.order(n: Int): [(Int, Int)]
saddle.impose(pages: [Graphic]): [Part]
saddle.impose_with_creep(pages: [Graphic], increment: Length): [Part]
```

Supply a nonempty array of equal-size pages in reading order. For a self-cover booklet, start with the front cover and finish with the back cover. Put any blank pages before the back cover if it must stay on the outside.

| Function | Result |
| --- | --- |
| `pad` | Append blank pages to reach the next multiple of four. A complete set stays unchanged |
| `order` | For a padded count `n`, return pairs of zero-based indices. Each pair is one side read left to right. The outside of each sheet comes first |
| `impose` | Pad the pages and return duplex parts from the outermost sheet inward. Each panel clips at trim |
| `impose_with_creep` | Apply the same layout with a shift per sheet. A positive increment moves both images toward the fold. The outermost sheet stays fixed, the next shifts by one increment and the third by two |

The parts have IDs `sheet-1`, `sheet-2` and so on. Use `order` to arrange your own spreads when you need different IDs, margins or sheet sizes.

**Example.** Print a reading copy and impose the same pages for stitching. Each page carries its page number in dots.

```pf
from std.binding import saddle

pages = for n in 1..8
  dots = for i in 0..n
    fill(disk(point(9mm + 7mm * i, 45mm), 2mm), color.black())
  frame(size(60mm, 90mm), dots)
emit reader = pages
emit sheets = saddle.impose(pages)
```

Open `reader.pdf` for the seven-page reading copy. The default export writes a two-page PDF for each 120 × 90 mm sheet under `sheets/`. To collect the four sheet sides in one PDF, use an [explicit export](../docs/guide/projects.md) from the `sheets` group. The table uses printed page numbers starting at one.

| Sheet | Outside, left and right | Inside, left and right |
| --- | --- | --- |
| Outer | Blank, 1 | 2, 7 |
| Inner | 6, 3 | 4, 5 |

For a typeset book, replace the page definition with `pages = art.pages("book.typ")` or `pages = art.pages("book.pdf")`. To shift the inner sheet by 0.1 mm, replace `saddle.impose(pages)` with `saddle.impose_with_creep(pages, 0.1mm)`. See [artwork and typesetting](../docs/pf/graphics.md).

## Perfect binding

```text
perfect.spine(pages: Int, thickness: Length): Length
perfect.cover(panel: Size, width: Length): Blank
```

`spine` counts leaves, including the blank reverse of an odd final leaf. Multiply that count by the thickness of one leaf to get the spine width. `cover` takes one panel size and a positive spine width. Pass a measured width directly when available.

**Example.** A 31-page text block on 0.1 mm stock has 16 leaves and a 1.6 mm spine.

```pf
from std.binding import perfect

spine = perfect.spine(31, 0.1mm)
cover = perfect.cover(size(80mm, 120mm), spine)
emit cover = [part(cover)]
```

Run `prtm build main.pf --view tool`. Looking at the outside, the panels from left to right are the back, spine and front. The blank measures 161.6 × 120 mm with creases at 80 and 81.6 mm.

## Sleeves and placement

```text
sleeve.blank(width: Length, depth: Length, height: Length): Blank

pose.translate(by: Point3): Pose
pose.compose(base: Pose, local: Pose): Pose
```

The [rectangular sleeve](packaging/README.md) has four panels and open ends. Supply three positive dimensions. Width and depth give the cross section. Height runs between the openings. The free edges meet at a butt seam.

`pose.translate` moves the origin by the given vector and keeps the axis directions. `pose.compose` places the local origin and axes in the coordinate system of the base. Use the resulting pose with `instance` to position a part in the [assembly](../docs/pf/physical.md).

**Example.** Place two 60 mm sleeves with 10 mm between them.

```pf
from std.packaging import sleeve
from std.layout import pose

body = part(sleeve.blank(60mm, 20mm, 90mm))
base = pose.translate(point3(10mm, 0mm, 0mm))
next = pose.compose(base, pose.translate(point3(70mm, 0mm, 0mm)))
emit sleeves = [
  instance("left", body, base)
  instance("right", body, next)
]
```

Run `prtm build main.pf --view model`. The first sleeve spans x = 10 to 70 mm. The second spans x = 80 to 140 mm. Each has the same 160 × 90 mm flat blank.
