# Design and intermediate representation

Evaluating a PF entry once produces the in-memory design shared by the dieline, artwork and model. For example, the back panel of a carton appears as contours on the dieline and as a folded panel in the model. The same part and face numbers identify it in both outputs.

## The design

### Parts, faces and joints

Each `emit` adds a group with a name, kind and range. Material ranges precede graphic pages in storage. The group list preserves source order for output. Contacts and the model use only the material range. Face numbers start at zero within each part. See [instance names](../pf/language.md#entry-points-and-modules).

The public `DesignView` pairs a slice of parts with a slice of groups. Its `materials()` view keeps contact indices stable. Its `ordered_items()` view traverses source order. Project declarations, file names, source spans and the resource cache stay outside the design. Each placed tile records its key, lower-left origin and size. Reverse drawings use the carrier width and tile width to turn the position once.

The [evaluator](../../src/eval/production.rs) shares each Blank across its derived values. The blank retains the translations of its design faces. At emission each part receives the developed contours, joints and material. Drawing and tooling paths retain their original segments.

Each joint references two faces on the same sheet and records a design fold angle and a manufacturing mark. Material data includes the bend widths in joint order, the sheet thickness and any overrides for the current fold angles. A joint without a pose override uses its design angle. Each adjacent face contributes half of the bend strip, and face numbers continue to refer to the original design faces.

An assembly Check records face numbers, spacing and the relevant glue area or target sheet number. The model uses these values to check contact after folding. See [Material and assembly](../pf/physical.md).

### Layers and colors

Each side keeps an ordered drawing tree and separate coverage passes. A `draw.bleed` node records permission to extend a layer at delivery, preserving the original drawing for review. Fills and strokes have their own color and overprint settings. Groups, clips and transforms retain their nesting and drawing order. Group opacity applies once to the composited group, even where two marks overlap.

Ink values retain explicit zeroes. An output backend collects the inks used across a side, then processes plate writes, overprints and knockouts in drawing order. The painted shape, clip and color operation determine the knockout area. An ink bounding box alone is insufficient.

External graphics retain color information with their resources. This includes the source ICC profile or untagged status, PDF output intents, tint transforms, transparency and overprint. A shared tint transform describes the joint effect of multiple colorants. Individual alternate colors apply only where the corresponding conversion is supported. See [Color and separations](../pf/color.md) for coverage by format.

### Operations and checks

The [order graph](../../src/eval/production/rules.rs) has one vertex per step and one main impression per side. It combines the declared dependencies with each pass's position relative to the main impression. A cycle or missing key rejects the part.

Tool paths enter the material frame once. Covers enter the mask renderer. A code frame retains its field, angle and rectangle. A trace refers to its own range of paths and a mask refers to its own coverage index. Two operations can share a display name without sharing coordinates. A variable code stays in the drawing tree until [record binding](../../src/variable.rs). Surface checks see the final drawing and the permitted predecessors. [Production examples](../pf/production.md) show the results.

### Resource loading

A [Graphic](../../src/eval/graphic.rs) holds a resource request or a clipped layer with fixed dimensions. `art.pages` shares a source across page references. The source supplies trim, visible bounds, bleed and one-based page numbers. A Typst fragment can carry parameters and additional inputs.

Layout can use a fixed image frame before reading the image. A request for natural dimensions, a baseline or actual artwork triggers resource loading. Identical requests within the same build can share results. Two placements of the same photo can share source pixels while their effective resolutions depend on the individual transforms.

Nontransparent pixels determine a raster's ink bounds. A fully transparent raster has no ink. A vector graphic without exact ink bounds has an unknown ink extent. Both cases set has_ink to false. A known typesetting baseline sets has_baseline to true.

The [design types](../../src/ir.rs) store data. The frontend manages source locations and diagnostics. The [build job](../../src/eval.rs) keeps read permissions, input snapshots and the resource cache. The intermediate representation stays in memory. Projects contain PF source, optional PM rules and the original assets.

## Derived data

Each view uses the parts of the design it needs. A dieline can leave a photo unread when its size plays no role in the sheet geometry.

| Data | Inputs | Result |
| --- | --- | --- |
| Flat topology | Regions and joints | Endpoints, orientation and one or two incident faces for each edge segment |
| Dieline | Topology, joint marks and trace steps | One line per through-cut, with creases where specified by marks |
| Printed side | Layers, coverage passes and referenced assets | Separate ink and finish data with source information and plate write order |
| Pose | Topology, bend widths, angles and root pose | Flat-section transforms, mid-surface positions and normals in the bends, and loop closure results |
| Material mesh | Flat material region, pose and thickness | Samples with flat coordinates, mid-surface positions and normals. Assembly checks and model export share the triangulation |
| Texture atlas | Printed side, sheet bounds and sampling settings | An image with physical coordinates. Dielines and scene lighting are separate |

PF stores lengths in integer nanometers and angles in integer microdegrees. The original geometry determines the flat topology. Pose calculations and sampling use double precision. Export converts units and axes to the destination format. The [output job](architecture.md) manages print conditions, ink mappings and preflight records.

## Atlas coordinates

### From sheet to pixel

For `--view textures --json` each entry in `views[].data.atlases` identifies the sheet, side, channel, file and dimensions. Both sides use the same flat bounding box. Each side has its own ink artwork, with separate grayscale masks for finishes.

| Field | Meaning |
| --- | --- |
| origin_mm | Lower-left corner (x₀, y₀) of the flat bounding box in millimeters |
| size_mm | Physical width and height (w, h) in millimeters |
| pixels | Image width and height (W, H) in pixels |
| u_from_front | u for the front, 1 − u for the reverse |
| first_row | The value top places the first row at the top of the image |

Let (x, y) be a point on the flat sheet viewed from the front. Normalize coordinates to a unit square with its origin at the lower left. Adjust the horizontal coordinate for the side and the vertical coordinate for image row order.

```text
u = (x − x₀) / w
v = (y − y₀) / h

Front image coordinates   = (u · W, (1 − v) · H)
Reverse image coordinates = ((1 − u) · W, (1 − v) · H)
```

These continuous coordinates measure from the image edges and are reversible. The center of pixel column i, row j is (i + 0.5, j + 0.5). Rounding to a pixel index identifies only the area of the pixel.

### A tear line on the back panel

The [tuck carton](../quality/geometry.md#tuck-carton-and-seal) prints its front and back panels on the same side of the sheet. After a 180° rotation, point (10, 5) on the back panel lies at (90, 48) mm on the flat sheet, where the tear line starts.

For an atlas with origin (−30, −16) mm, size 160 × 160 mm and resolution 1600 × 1600 pixels, the formulas give (u, v) = (0.75, 0.4). This corresponds to (1200, 960) on the front image and (400, 960) on the reverse. Changing the fold angle moves the tear line in space while the sample stays fixed to the sheet.
