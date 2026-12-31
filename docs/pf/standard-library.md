# PF standard library

These functions are available in every PF file. For alignment, imposition, binding and packaging, import a [bundled PF module](../../library/README.md).

[Types](#type-aliases) · [Arrays and text](#intrinsics) · [Paper](#paper--parts-and-blanks) · [Drawing](#draw--paths-and-layers) · [Color](#color--appearance-and-separations) · [Artwork](#art--external-graphics-and-typesetting) · [Math](#math--numeric-functions)

[Sides](#side--reading-coordinates) · [Tools](#tool--path-sets) · [Finishes](#finish--coverage-and-passes) · [Codes](#code--qr-codes) · [Order](#step--dependencies) · [Surface checks](#rule--surface-checks) · [Folds](#form--flat-material-and-spatial-mapping) · [Assembly](#fit--static-assembly-checks)

## Reading a signature

Each section starts with the function signatures. Parameters appear in call order inside parentheses. The type after the closing parenthesis is the result. In PF source, supply values by position or by name. Put named arguments last.

| Notation in this reference | How to call the function |
| --- | --- |
| `size: Size` | Supply a pair of lengths, such as `(80mm, 50mm)` |
| `thickness: Length = 0mm` | Omit the argument to use `0mm` |
| `side: Side = side.front()` | Omit the argument to use `side.front()` |
| `id: Text?` | Omit the argument to leave the mark anonymous. To give it a name, pass `id = "gloss"` |
| `[T]` | An array whose elements have the same type `T` |

`?` marks a parameter you can omit in the cases described under the function. To omit an argument, leave it out entirely. An empty string or array is a supplied value with its own rules.

**Example.** Save this as `label.pf` and run `prtm build label.pf`. The result is an 80 × 50 mm label with a solid black disk. The call to `part` supplies the blank by position and the artwork by name.

```pf
blank = paper.flat((80mm, 50mm))
disk = paper.disk((40mm, 25mm), 8mm)
emit [part(blank, front = [draw.fill(disk, color.black())])]
```

## Type aliases

```
Point3  = (Length, Length, Length)
Axis    = (Real, Real, Real)
Pose    = (Point3, Axis, Axis)
Matrix  = (Real, Real, Real, Real, Length, Length)
Region  = [Path]
```

A `Point` gives coordinates (`x`, `y`). A `Size` gives width and height (`w`, `h`). Each accepts a pair of lengths in a typed context. A `Pose` holds an origin and two perpendicular unit vectors for the X and Y axes. A `Matrix` acts on a drawing in the plane. A `Region` consists of one or more closed paths.

| Values | Types |
| --- | --- |
| Lines and contours | `Segment`, `Path` |
| Material and assembly | `Joint`, `Blank`, `Part`, `Check`, `Panel`, `Seam`, `Face`, `Tile`, `Placement` |
| Marks | `Step`, `Side`, `Coverage`, `CodeFormat` |
| Artwork and color | `Layer`, `Graphic`, `Color`, `Ink` |

All values are immutable. See [types and units](language.md#types) for scalar types, tuples, arrays and rounding.

## Intrinsics

```text
len(xs): Int
reverse(xs: [T]): [T]
repeat(value: T, count: Int): [T]
range(n: Int): [Int]
append(xs: [T], value: T): [T]
concat(xs: [[T]]): [T]
all(xs: [Bool]): Bool
max(a: T, b: T): T
min(a: T, b: T): T
inMM(length: Length): Real
point(x: Length, y: Length): Point
size(w: Length, h: Length): Size
text(x): Text
```

| Function | Accepted input and result |
| --- | --- |
| `len` | Takes an array and counts its elements |
| `reverse` | Takes an array and returns the same elements in reverse order |
| `repeat` | Takes a value of any known type and a nonnegative count. Zero returns an empty array |
| `range` | Produce the integers from 0 up to but excluding `n`. The count must be nonnegative |
| `append` | Return a new array ending with the supplied value |
| `concat` | Flatten one level, retaining array order |
| `all` | Return true if every item is true, including for an empty array |
| `max`, `min` | Select the larger or smaller of two numbers or quantities of the same type |
| `inMM` | Return the length in millimeters, as a real |
| `point`, `size` | Build a position or dimensions from two lengths |
| `text` | Convert an `Int`, `Real` or `Bool` to text or keep a text value unchanged |

`repeat(3mm, 2)` gives `[3mm, 3mm]`. Use [slices](language.md#slices-and-order) to reorder just part of an array.

`text` writes integers in decimal and Booleans as `"true"` or `"false"`. For reals it uses the shortest sequence of significant digits that recovers the original value, expanded into ordinary decimal notation. It chooses the nearest candidate, breaking ties with an even last digit. Zero becomes `"0"` and `text(1e-5)` gives `"0.00001"` in every locale.

## Common constructions

The [prelude](../../library/prelude.pf) is a PF module loaded automatically. These short names use the same geometry, colors and layers as the qualified calls below. Local declarations take precedence over prelude functions.

```text
flat(size: Size, thickness: Length = 0mm): Blank
bifold(panel: Size): Blank
blank(outer: Region, holes: [Region] = []): Blank
rect(at: Point, size: Size): Region
disk(at: Point, radius: Length): Region
contours(area: Region): [Path]
line(to: Point): Segment
cubic(a: Point, b: Point, to: Point): Segment
path(start: Point, segments: [Segment], closed: Bool = false): Path
fill(area: Region, color: Color): Layer
clip(window: Region, layer: Layer): Layer
at(layer: Layer, p: Point): Layer
rgb(hex: Text): Color
spot(name: Text, hex: Text): Color
frame(size: Size, layers: [Layer]): Graphic
param(name: Text, value: Text): (Text, Text)
trace(kind: Text, paths: [Path], side: Side = side.front()): Step
mask(kind: Text, region: Region, side: Side = side.front()): Step
coding(field: Text, area: Region, side: Side = side.front()): Step
crease(a: Text, b: Text, angle: Angle = 90deg): Seam
axis(x: Real, y: Real, z: Real): Axis
point3(x: Length, y: Length, z: Length): Point3
pose3(origin: Point3, x: Axis, y: Axis): Pose
```

`blank` makes one face from the outer contour and holes. `at` translates a layer. `spot` gives a full tint with an sRGB alternate. `param` makes one Typst input pair. Use `trace` for paths, `mask` for solid areas and `coding` for a QR placement whose field and ID are the same. `mask("white", area)` uses a White ink underlay. Other names give `finish.cover` with full coverage. Use the qualified functions for variable tints, explicit IDs or overprinting.

### Named panels

```text
panel(key: Text, x: Length, y: Length, w: Length, h: Length): Panel
hinge(a: Text, b: Text, angle: Angle, mark: Text = ""): Seam
develop(panels: [Panel], seams: [Seam], thickness: Length,
        radius: Length, corners: Text = "relief"): Blank
face(blank: Blank, key: Text): Face
locate(face: Face, p: Point): Point
on(face: Face, layer: Layer): Layer
clearance(inner: Face, outer: Face, clearance: Length): Check
bond(inner: Face, outer: Face, area: Region, separation: Length = 0mm): Check
contact(local: Face, other: Part, face: Text, separation: Length = 0mm): Check
```

Give each rectangular panel a unique key. `hinge` connects a pair of keys. `crease` adds a crease mark. `develop` lays out the [finished dimensions](physical.md#starting-from-finished-dimensions) with corner relief by default. `face` retrieves a panel on that blank. Map a point with `locate` or an entire layer with `on`. Supply both in the shared design coordinates.

`clearance` and `bond` require faces of the same blank. A `contact` names a face on another explicit instance. Attach the resulting checks to the local blank’s part. The [assembly checks](#fit--static-assembly-checks) use the same distances and surface conventions.

### Placing a tile

```text
tile(size: Size, front: [Layer] = [], reverse: [Layer] = [], marks: [Step] = []): Tile
place(key: Text, tile: Tile, at: Point): Placement
part(blank: Blank, front: [Layer] = [], reverse: [Layer] = [],
     marks: [Step] = [], placed: [Placement] = [], checks: [Check] = []): Part
instance(key: Text, part: Part, pose: Pose?): Part
```

A tile keeps its artwork and marks together when translated onto a sheet. Use a distinct placement key for each copy. The position specifies the lower-left corner on the front. The reverse uses the corresponding position when the sheet is turned over. The artwork itself stays legible.

```pf
circle = disk(point(10mm, 10mm), 5mm)
badge = tile(size(20mm, 20mm)
  front = [fill(circle, color.black())]
  reverse = [fill(circle, rgb("#1859CF"))]
  marks = [mask("varnish", circle)]
)
row = for i in 0..3
  place("badge-" + text(i), badge, point(5mm + 25mm * i, 5mm))
emit sheet = [part(flat(size(80mm, 30mm)), placed = row)]
```

The placement rectangle must fit inside the blank’s bounding box. It supplies neither a cut contour nor a clip. Clip artwork explicitly and check clearances from holes or neighboring copies. Placed layers follow the part’s own layers in placement order. Each placement prefixes local mark IDs, code IDs and data fields with its key and a slash. A variable field `lot` on the first tile above would read the record key `badge-0/lot`.

## paper · Parts and blanks

```text
paper.add(part: Part, front: [Layer] = [], reverse: [Layer] = [],
          marks: [Step] = [], checks: [Check] = []): Part

paper.flat(size: Size, thickness: Length = 0mm): Blank
paper.bifold(panel: Size): Blank
paper.join(a: Int, b: Int, angle: Angle, mark: Text = ""): Joint

paper.rect(at: Point, size: Size): Region
paper.disk(at: Point, r: Length): Region
paper.outset(area: Region, amount: Length): Region
paper.opposite(blank: Blank, area: Region): Region
```

| Function | Geometry |
| --- | --- |
| `flat` | One rectangular face starting at the origin. Both dimensions must be positive. Thickness is nonnegative |
| `bifold` | Two equal panels side by side, joined by a 90° ideal hinge marked `"crease"`. A 40 × 50 mm panel gives an 80 × 50 mm blank |
| `rect` | Rectangle with lower left at `at` and two positive dimensions |
| `disk` | Disk centered at `at`, with positive radius `r`. The contour starts at the rightmost point |
| `outset` | Expand a rectangle, a uniformly rounded rectangle or a full circular arc by a nonnegative distance. Zero preserves any region |
| `opposite` | Reflect the area horizontally between the left and right edges of the flat blank |

For a positive outset, rectangles must be axis-aligned. An expanded rectangle has round corners. A second expansion increases their radii and keeps their centers fixed. For a thick folded piece, specify the faces and bend radius with [form](#form--flat-material-and-spatial-mapping).

### Join two faces

`paper.join` connects two distinct faces along their shared edge. `a` and `b` are zero-based indices in the face array. The design angle sets the fold. An empty `mark` leaves the join unmarked. Use `"crease"` for a crease or `"fold"` for a fold line. `"cut"` and `"slit"` are reserved for cuts.

For example, `paper.join(0, 1, 0deg, "crease")` puts a crease between the first two faces and leaves them flat. See [joins and fold axes](physical.md#joins-and-fold-axes).

### Assemble a part

`part` starts with the blank at the identity pose. Put layers on `front` or `reverse`, marks in `marks` and requirements in `checks`. Each array defaults to empty. `paper.add` returns a copy with the supplied arrays appended to the corresponding arrays. The last layer draws on top. Optional [dependencies](#step--dependencies) define the local order used by surface checks.

`instance` assigns an ID to an anonymous part. Omit `pose` to keep its position or supply an absolute pose. A named part may appear once per entry. See [instance IDs](language.md#composing-a-part).

| Read-only field | Type | Meaning |
| --- | --- | --- |
| `blank.size`, `part.size` | `Size` | Width and height of the developed material, including bend strips |
| `blank.width`, `part.width` | `Length` | Horizontal extent of the flat layout |
| `blank.height`, `part.height` | `Length` | Vertical extent of the flat layout |
| `blank.thickness`, `part.thickness` | `Length` | Uniform stock thickness |
| `blank.region` | `Region` | Contours of all faces. An even-odd fill preserves the holes |

## draw · Paths and layers

```text
draw.line(to: Point): Segment
draw.cubic(c1: Point, c2: Point, to: Point): Segment
draw.arc(center: Point, to: Point, ccw: Bool = true): Segment
draw.path(start: Point, segments: [Segment], closed: Bool = false): Path

draw.fill(region: Region, color: Color, overprint: Bool = false): Layer
draw.stroke(path: Path, color: Color, width: Length, overprint: Bool = false): Layer
draw.knockout(area: Region): Layer
draw.clip(region: Region, layer: Layer): Layer
draw.group(layers: [Layer], opacity: Real = 1.0): Layer
draw.transform(layer: Layer, matrix: Matrix): Layer
draw.bleed(layer: Layer, edges: [Path]?, id: Text?): Layer
```

### Build contours from segments

`draw.path` starts at `start` and follows one or more segments in array order. A line specifies its endpoint. A cubic Bézier segment specifies two control points and an endpoint. Set `closed = true` for a region boundary. PF adds a straight segment back to the start if needed.

An arc takes a center and an endpoint. The current point and endpoint must lie at the same positive distance from the center. The default direction is counterclockwise. Set `ccw = false` for clockwise. Coincident endpoints describe a full circle.

### Fill, stroke, and composite

| Function | Effect |
| --- | --- |
| `fill` | Fill the region using the even-odd rule |
| `stroke` | Center a positive-width stroke on a path, with butt caps and round joins |
| `knockout` | Clear the ink components of the current impression inside the area |
| `clip` | Keep only the part of the layer inside the region |
| `group` | Draw layers from bottom to top and apply opacity once to the result. Opacity ranges from 0 to 1. An empty group is transparent |
| `transform` | Apply an invertible affine transform to the layer and its clip, working from the inside out |
| `bleed` | Allow the selected background layer to extend past specified cut edges |

Fills and strokes knock out underlying inks by default. Overprinting requires explicit ink tints. The matrix `(a, b, c, d, tx, ty)` maps `(x, y)` to `(ax + cy + tx, bx + dy + ty)`. Its determinant must be finite and nonzero.

Omit `edges` to allow extension around the whole contour. To select edges, pass a nonempty array of paths that follow complete cut edges. An optional `id` identifies the set. The [bleed setting](graphics.md#bleed) gives the distance.

## color · Appearance and separations

```text
color.rgb(hex: Text): Color
color.lab(l: Real, a: Real, b: Real): Color
color.ink(name: Text, alternate: Color?): Ink
color.tint(parts: [(Ink, Real)]): Color
color.black(): Color
```

### Specify appearance

`color.rgb` takes an sRGB value in `"#RRGGBB"` form. Hex digits are case-insensitive. Each component is divided by 255. `color.lab` uses CIELAB with a D50 white point and the 2° standard observer. Lightness ranges from 0 to 100. The other two coordinates are finite reals.

### Specify inks and tints

| Ink | Arguments to `color.ink` |
| --- | --- |
| Process | Supply only the exact name `"Cyan"`, `"Magenta"`, `"Yellow"` or `"Black"` |
| Spot | Supply a name and the solid ink’s alternate appearance from `color.rgb` or `color.lab` |

`"None"` and `"All"` are reserved. Keep the same alternate appearance for each spot name throughout a job. Names must be nonempty, without control characters or surrounding whitespace.

`color.tint` takes one pair per ink, with a tint from 0 to 1. Each name can occur once. A zero tint writes zero on that plate. An empty list supplies no components. It clears underlying inks in knockout mode and leaves them intact when overprinting. `color.black()` gives solid process Black alone, equivalent to `color.tint([(color.ink("Black"), 1.0)])`.

**Example.** Save this as `spot.pf` and run `prtm build spot.pf --view plates`. The rectangle prints on Ocean Blue. The overprinting disk adds Black without removing the blue beneath it.

```pf
blue = color.ink("Ocean Blue", color.rgb("#1859CF"))
base = paper.rect((5mm, 5mm), (40mm, 20mm))
dot = paper.disk((25mm, 15mm), 8mm)
emit [part(paper.flat((50mm, 30mm)), front = [
  draw.fill(base, color.tint([(blue, 1.0)])),
  draw.fill(dot, color.black(), overprint = true),
])]
```

For white ink, define a spot such as `color.ink("Opaque White", color.rgb("#FFFFFF"))`. A tint of 1.0 deposits solid ink. See [color and separations](color.md) and the [separation reference values](../quality/print.md#separation-reference-values).

## side · Reading coordinates

```text
side.front(): Side
side.reverse(): Side
```

Draw each side as the reader sees it. Marks default to `side.front()`. Pass `side = side.reverse()` to work on the back. PF maps a reverse tool path back to the physical front for cutting.

## tool · Path sets

```text
tool.trace(recipe: Text, paths: [Path], side: Side = side.front(), id: Text?): Step
```

`tool.trace` takes a nonempty array of directed paths and a recipe such as `"perforate"` or `"slit"`. A slit opens the material. Full cuts come from the blank, so `"cut"` is reserved. Put fold marks on joins to stop them at holes. Omit `id` for an anonymous mark or name it to refer to it in [step dependencies](#step--dependencies).

## finish · Coverage and passes

```text
finish.solid(area: Region): Coverage
finish.level(area: Region, value: Real): Coverage
finish.union(a: Coverage, b: Coverage): Coverage
finish.intersect(a: Coverage, b: Coverage): Coverage
finish.subtract(a: Coverage, b: Coverage): Coverage
finish.cover(recipe: Text, mask: Coverage, side: Side = side.front(), id: Text?): Step
finish.varnish(area: Region, side: Side = side.front(), id: Text?): Step
finish.ink(ink: Ink, mask: Coverage, under: Bool, side: Side = side.front(), id: Text?): Step
```

A coverage value ranges from 0 to 1. `solid` gives full coverage inside the area. `level` takes a value in the same range. Outside the area the value is zero.

| Operation at a point | Coverage |
| --- | --- |
| `union(a, b)` | a + b − ab |
| `intersect(a, b)` | ab |
| `subtract(a, b)` | a(1 − b) |

Intersections and differences can divide up to 12 source regions into cells. The same limit applies to a fractional union on a technical spot plate. Solid unions can overlay their areas directly. Grayscale masks can also overlay larger unions.

`finish.cover` associates a named recipe with the mask. `finish.varnish` uses the recipe `"varnish"` at full coverage. `finish.ink` specifies an ink on a separate mask. Set `under` to `true` for an underlay and `false` for an overlay. Surface checks use this relation to the artwork.

Use a recipe name such as `"glue"`, `"foil"` or `"varnish"`. A custom recipe keeps its spelling. Omit `id` for an anonymous mark. Independent marks can reuse a recipe. Give each occurrence a unique ID if another mark or check refers to it.

## code · QR codes

```text
code.qr(): CodeFormat
code.variable(id: Text, area: Region, field: Text, format: CodeFormat,
              angle: Angle = 0deg): Layer
code.later(id: Text, area: Region, field: Text, format: CodeFormat,
           side: Side = side.front(), angle: Angle = 0deg): Step
```

Pass `code.qr()` as `format` and an axis-aligned rectangle as `area`. Positive angles rotate counterclockwise about the rectangle’s center. Step IDs and code IDs share one namespace within a part.

| Function | Placement and data |
| --- | --- |
| `variable` | Put the returned layer in the artwork. `--record` supplies a JSON object with a nonempty string at `field`. The symbol prints in process Black with a four-module quiet zone |
| `later` | Put the returned mark in `marks`. It records a field and frame without drawing the code. The rotated frame must fit the blank’s bounds |

See [two ways to mark a code](production.md#two-ways-to-mark-a-code) for a complete entry and record.

## step · Dependencies

```text
step.after(later: Step, earlier: Step): Step
```

`step.after` returns a copy of `later` that depends on `earlier`. Both steps require IDs. Register the returned step and the earlier step once each on the same part. Step and code IDs must be nonempty, without control characters or surrounding whitespace. A missing predecessor, duplicate ID or cycle stops the build.

For several predecessors, `step.after(step.after(c, a), b)` puts `c` after both `a` and `b`. Marks can share a recipe without an order. A dependency expresses a local constraint on one part. Array order, PM file order and PDF layer order do not establish dependencies.

## rule · Surface checks

```text
rule.no_ink(area: Region, before: Step?, except: [Ink] = [], side: Side?): Check
rule.no_varnish(area: Region, before: Step?, side: Side?): Check
rule.solid_ink(area: Region, ink: Ink, before: Step?, side: Side?): Check
```

Place the returned values in `checks`. With `before`, PF checks the surface immediately before the named step in every allowed processing order. Without `before`, it checks the completed surface. Omit `side` to use the target step’s side, or the front if there is no target. An explicit side must match the target.

| Function | Requirement throughout `area` |
| --- | --- |
| `no_ink` | No deposited ink except the inks listed in `except`. An empty list permits none |
| `no_varnish` | No coverage from the PF recipe `"varnish"`. PM maps change export names and process metadata only |
| `solid_ink` | Full coverage of the specified ink |

**Example.** Save this as `gloss.pf` and run `prtm build gloss.pf`. The 12 mm disk gets a coat of varnish. A 20 × 20 mm square on the right stays clear of ink and varnish.

```pf
disk = paper.disk((15mm, 15mm), 6mm)
zone = paper.rect((35mm, 5mm), (20mm, 20mm))
emit [part(paper.flat((60mm, 30mm)),
  front = [draw.fill(disk, color.black())],
  marks = [finish.varnish(disk)],
  checks = [rule.no_ink(zone), rule.no_varnish(zone)],
)]
```

See [checking a reserved area](production.md#check-a-reserved-area) for a check before a specific operation.

## art · External graphics and typesetting

```text
art.svg(file: Text, size: Size?): Graphic
art.pages(file: Text): [Graphic]
art.frame(size: Size, layers: [Layer]): Graphic
art.raster(file: Text, size: Size): Graphic
art.typst(file: Text, size: Size?, params: [(Text, Text)] = [],
          inputs: [Text] = []): Graphic
```

### Choose a source

The `file` argument is a string literal relative to the PF file containing the call. All supplied dimensions must be positive. Typst sources require a build of prtm with Typst support.

| Function | Source and dimensions |
| --- | --- |
| `svg` | Use the physical width and height of an SVG. Supply `size` to override its viewport |
| `art.pages` | Read a PDF or a complete Typst document with the extension `.pdf` or `.typ`. The array follows document order, starting at index zero |
| `frame` | Clip layers to a rectangle starting at the origin. Empty layers create a blank graphic |
| `raster` | Place a bitmap at the required physical `size` |
| `art.typst` | Set a UTF-8 `.typ` fragment in a fixed frame, or omit `size` for the content’s natural dimensions |

To typeset a fragment at natural size with custom inputs, use `art.typst("title.typ", params = [("name", "PINE")])`.

For example, `art.pages("book.pdf")[1]` selects the second page. Emit that graphic directly to preserve the source bleed or use `art.frame(page.size, [page.layer])` to crop it to trim.

### Pass values to Typst

`params` contains string pairs such as `[("name", "PINE"), ("pieces", text(n))]`. Keys match `[A-Za-z_][A-Za-z0-9_]*` and are unique and case-sensitive. Typst receives the values unchanged through `sys.inputs`, sorted by key.

List all direct and transitive file dependencies in `inputs` as an array of string literals. The fragment and each additional file must resolve to distinct paths. For a complete document loaded through `art.pages`, declare additional inputs and fonts in [Printarium.pm](../guide/projects.md#shared-typst-documents).

### Read graphic metrics

| Field | Type | Meaning |
| --- | --- | --- |
| `layer` | `Layer` | Drawing ready for placement |
| `width`, `height` | `Length` | Trim dimensions |
| `size` | `Size` | The same dimensions as a pair |
| `trim` | `(Point, Point)` | Lower left at the origin, upper right at `size` |
| `bounds` | `(Point, Point)` | Visible page rectangle in trim coordinates |
| `bleed` | `(Point, Point)` | Bleed rectangle in the same coordinates |
| `has_ink` | `Bool` | Whether a nonempty ink bounding box is known |
| `ink_min`, `ink_max` | `Point` | Lower-left and upper-right corners of that box |
| `has_baseline` | `Bool` | Whether a single horizontal baseline is known |
| `baseline` | `Length` | Height of that baseline above the bottom edge |

Check `has_ink` and `has_baseline` before reading the corresponding coordinates. A false flag means the coordinates are unavailable. To center a page by trim, use [alignment](../../library/README.md#alignment). See [artwork and typesetting](graphics.md) for the metrics each format supplies.

## math · Numeric functions

```text
math.real(n: Int): Real
math.sin(a: Angle): Real
math.cos(a: Angle): Real
math.sqrt(x: Real): Real
```

`math.real` converts an integer to the nearest finite binary64 value. Ties round to even. A value beyond the representable range raises an error.

`sin` and `cos` take angles and give exact results at integer multiples of 90°. `sqrt` takes a nonnegative real.

## form · Flat material and spatial mapping

```text
form.fold(faces: [Region], joints: [Joint] = [],
          thickness: Length = 0mm, radius: Length = 0mm): Blank
form.develop(faces: [Region], joints: [Joint],
             thickness: Length, radius: Length, corners: Text = "strict"): Blank
form.cylinder(a: Int, b: Int, width: Length, angle: Angle, mark: Text = ""): Joint
form.pose(blank: Blank, angles: [(Int, Int, Angle)]): Blank
form.point(blank: Blank, face: Int, p: Point): Point
form.place(blank: Blank, face: Int, layer: Layer): Layer
```

### Choose a dimensional reference

Supply at least one face. Number the faces from zero in array order. The first face anchors the model. Bend zones leave the face numbers unchanged.

| Function | What the dimensions describe |
| --- | --- |
| `fold` | Existing flat material. Each side of a join contributes half the bend width. Original coordinates and crease positions stay fixed |
| `develop` | Finished dimensions measured to the intersections of extended reference surfaces. Use axis-aligned rectangles. The design angles determine tangent points, bend widths and offsets in the flat layout |

Use `develop` for design angles with magnitude below 180°. In `form.develop` the default `corners = "strict"` preserves the ends of bend zones and reports where trimming is needed. `corners = "relief"` permits notches. For a return fold, use `fold` with known flat dimensions. See [sheet geometry](physical.md).

### Set thickness and bend radius

Stock thickness and inside bend radius are nonnegative. Both default to zero in `fold`, giving an ideal hinge. A bend through thick stock needs a positive inside radius. A bend zone of positive width can turn at most 180° in either direction.

`form.cylinder` supplies a positive flat bend width for a particular join. It uses the same face indices and mark as `paper.join`. For example, `form.cylinder(0, 1, 2mm, 180deg)` describes a return fold with a 2 mm bend zone. In `form.develop`, an explicit width must be an even number of nanometers and the angle must be nonzero. The reference radius equals the width divided by the absolute angle in radians.

### Change the pose and place artwork

`form.pose` changes the current fold angles of a blank. Give each affected pair of joined faces once. The design angles, bend widths and creases stay fixed. For example, `form.pose(blank, [(0, 1, 0deg)])` opens the join between faces 0 and 1.

`form.point` maps a point in sheet-wide design coordinates to its position on one face in the flat layout. `form.place` applies the same translation to a layer, which may extend beyond the face. For `fold` the translation is zero. Place a drawing that spans several faces directly in flat coordinates.

## fit · Static assembly checks

```text
fit.gap(inner: Int, outer: Int, clearance: Length): Check
fit.bond(inner: Int, outer: Int, area: Region, separation: Length = 0mm): Check
fit.contact(local: Int, other: Text, face: Int, separation: Length = 0mm): Check
```

Put these checks in `part` or `paper.add` and build the model. Distances measure the signed gap between material surfaces in the current pose. Supply nonnegative distances. The faces must be parallel with matching front normals and overlap in projection over a positive area.

| Function | Relationship checked |
| --- | --- |
| `gap` | The front of `inner` and the back of `outer` on the same part are at least `clearance` apart |
| `bond` | Those surfaces are exactly `separation` apart over the whole adhesive area. Supply the region in flat coordinates and add a separate glue mask to specify adhesive coverage |
| `contact` | The back of `local` and the front of `face` on the part identified by `other` are exactly `separation` apart |

For `bond` and `contact`, the default separation is zero. See [parts and assembly](physical.md) for pose, overlap and clearance measurements.
