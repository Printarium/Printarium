# Geometry and assembly reference values

A single flat layout supports three checks. The evaluated design gives material area and face connections. The dieline PDF shows the actual cuts and creases. The model gives positions and surface orientations after folding.

Lengths and coordinates are in millimeters and areas in square millimeters unless otherwise stated. Spatial bounds list the X, Y and Z intervals in that order. Face and sheet indices start at zero. The fixtures use synthetic dimensions to check [geometry and static assembly](../pf/physical.md).

## Running the tests

Run these commands from the repository root. The full artwork examples use the embedded Typst engine.

```sh
cargo test --locked --all-features --lib
cargo test --locked --all-features --test design --test dieline --test material --test fit --test textures --test model
```

The [design tests](../../tests/design.rs) calculate areas and lengths from the boundaries. The [dieline tests](../../tests/dieline.rs) read the PDF TrimBox and sum the straight segments in each operation layer. The error in each dimension and line length is less than 0.002.

For circular holes, the tests calculate arc lengths from the source geometry and check the curve commands separately in the PDF. The outer perimeter excludes the hole edges. The total cut length includes them.

## Flat layouts and folded positions

| Sample | Flat layout | Folded position or registration |
| --- | --- | --- |
| [Folding card](../../tests/fixtures/fold.pf) | 100 × 60, crease length 60, outer perimeter 320 | The circle center (95, 55) moves to (60, 55, −35). The front of the right panel faces +X |
| [Rectangular sleeve](../../library/packaging/README.md#rectangular-sleeve) | 160 × 90, creases at x = 60, 80 and 140, each 90 long | Four faces with the back panel at z = −20. The left and right free edges meet, leaving both ends open |
| [Six-sided box](../../tests/fixtures/box.pf) | 6 faces, 5 axes, area 13,350, combined axis length 390, outer perimeter 500 | Bounds [0, 100] × [0, 45] × [−15, 0]. The back panel faces −Z |
| [Card with a punched hole](../../tests/fixtures/hinge.pf) | Area 1800 − 25π, total cut length 180 + 10π. Two creases of length 10 lie above and below the hole | Both creases share one axis of rotation. The hole stays open |
| [Four-face loop](../../tests/fixtures/cycle/closed.pf) | Four faces and four joins. The two horizontal construction edges leave no marks on the dieline | Both paths to the upper right face give the same pose. The point (20, 20) moves to (10, 20, −10) |
| [Two-sided hangtag](../../tests/fixtures/tag/tag.pf) | 55 × 90, hole radius 2.5, six peaks on the reverse | The hole center at (12, 80) on the front maps to (43, 80) on the reverse. Each side reads upright |

## Tuck carton and seal

The [zero-thickness carton](../../tests/fixtures/carton/flat.pf) consists of the carton body and a separate seal. The front panel stays in its flat position with the lower left corner at (0, 68).

| Face indices | Parts in order |
| --- | --- |
| 0–4 | Front, bottom, back, glue flap, top |
| 5, 6 | Left and right end flaps |
| 7, 8 | Left and right tuck tabs |
| 9, 10 | Left and right bottom dust flaps |
| 11, 12 | Left and right top dust flaps |

### Body and slits

The 13 faces have a total area of 100 × 128 + 2 × 45 × 15 + 2 × 43 × 10 + 4 × 15 × 10 = 15,610.

The face perimeters add up to 1908. The 12 joins span 636. Four more edges lie between end flaps and dust flaps, on face pairs (5, 9), (5, 11), (6, 10) and (6, 12). Each is 10 long and becomes a pair of free edges when slit.

```text
Outer perimeter  = 1908 − 2 × (636 + 40) = 556
Total cut length = 556 + 40 = 596
```

The outer perimeter calculation subtracts each shared edge twice, once per face. Each slit contributes one cut to the toolpath.

### Artwork and finishing

| Location | Expected result |
| --- | --- |
| Tear line on the back | A straight line from (90, 48) to (82, 48), then a cubic curve to (82, 36) with control points (76, 48) and (76, 36), in order. The entire tear line appears once |
| Front panel | Tree center (17, 90.5), lower left corner of title (33, 80.5), decorative band with 12 peaks |
| Upper left dust flap | The circle center (−5, 119) folds to (0, 108, −6) |

The folded bounds are [0, 100] × [68, 113] × [−15, 0]. The glue flap lies in the plane of the top panel. Both tuck tabs lie in the plane of the back panel. This fixture checks positions. The board fixture below checks clearance between layers.

### Seal

The seal is the second part. It measures 14 × 10, with area 140 and total cut length 48. Its fold axis is 10 long. Only the perimeter appears on the dieline.

One half attaches to the back and the other to the right end flap. The midpoint of the axis is (100, 91, −15). Exporting the body alone produces the same body artwork, dieline and texture atlas as exporting both parts together.

## Varying one input at a time

| Change | Expected result |
| --- | --- |
| Divide a rectangle with an unmarked zero-angle join | Artwork and cut edges stay the same |
| Add a crease mark to that join | Only the crease line appears as an additional operation |
| Change the current fold angle on a fixed dieline | The pose changes. The dieline and atlases stay identical |
| Reorder faces and update references while keeping the same root face | Corresponding faces retain their geometry and pose |
| Reverse the contour winding or swap the two face indices in a join | Normalized cut edges and folded poses are unchanged |
| Separate adjacent edges by 1 nm and request a join | Topology reports a missing shared edge |
| Duplicate a join, overlap faces or request a join at a single point of contact | Construction or topology reports the conflict |
| Fold several noncollinear shared segments around one axis | A nonzero angle triggers a fold-axis diagnostic |

### Two paths to one face

The [inconsistent loop](../../tests/fixtures/cycle/conflict.pf) changes the upper part of the vertical fold axis from 90° to 80°. The [pose solver](../../src/pose/tests.rs) follows 0 → 1 → 3 and checks the result against 0 → 2 → 3.

Both paths place the shared endpoint (10, 10) at the same position, but the face orientations differ by 10°. At a distance of 10 from the axis, corresponding points are about 1.743115 apart. The model reports both conflicting paths. The flat dieline still builds.

### Two open slits that form a loop

Consider two slit paths in a 20 × 20 face.

- A runs from (5, 5) through (15, 5) to (15, 15).
- B runs from (15, 15) through (5, 15) to (5, 5).

Either path alone increases total cut length from 80 to 100. Together they enclose a region, so the [slit check](../../src/topology/tests.rs) reports a split face. To cut out this region as a hole, use an inner contour. Repeating one slit produces an overlap diagnostic.

## Material and bending

### Construction and evaluation

The `part` constructor takes a Blank. For example, `part(form.fold([face]))` defines a flat part of zero thickness. Passing an array of regions or join arguments directly to `part` produces a type diagnostic at the call.

Material construction checks for negative thickness, repeated pose assignments on one join and explicit bend widths of zero or less.

The [evaluation tests](../../tests/design.rs) also exercise shared paths. Each region contains 4096 path references. Copying four regions or glue-area checks succeeds. Copying 4096 of them exceeds the memory budget before allocation. Both cases count the path references that the copy would consume.

### Tuck carton made of board

The [board fixture](../../tests/fixtures/carton/board.pf) places the origin at the virtual lower left corner of the front panel. The board is 0.40 thick with an inside radius of 0.30. At 90°, the neutral radius is 0.50, the bend width is 0.785398 and the tangent setback on each face is 0.50.

The carton still has 13 faces. Each of its 12 joins produces one bend zone.

| Measurement | Value |
| --- | --- |
| Distances between creases on the front, left to right and bottom to top | 99.785398 and 44.785398 |
| Crease spacing along the back height and end flap depth | 44.335398 and 14.285398 |
| Inset of the dust flap root from the end flap crease | 0.50 |
| Offset of the glue flap mid-surface inward from the top panel mid-surface | 0.45, comprising 0.40 of board and 0.05 of adhesive |
| Start of the tear line in the flat layout | (90, −19.570796) |
| Start of the glue zone in the flat layout | (4, −65.906194) |

### Fixed dielines and folded surfaces

The [material tests](../../tests/material.rs) and [pose tests](../../src/pose/tests.rs) vary bend direction, contour winding and join order. Each face contains half the bend zone. Creases and holes keep their positions on the original dieline.

| Case | What to check |
| --- | --- |
| 90°, −90° and flat, traversing the join in both directions | Positions and normals at both tangents, and spacing between front and reverse. Flattening retains the design width of the zone |
| Punched card with bend width 2 and current angle 180°, 0° or −180° | Both creases are 10 long and the hole stays open. All three poses have identical dielines and atlases. A 180° fold uses the specified width because the virtual sharp corner has no finite intersection |
| Oblique axis from (0, 0) to (12, 9) | Three angles (−60°, 0° and 60°), four winding combinations and two join orders give 24 cases. Mid-surface positions and normals agree at both endpoints |
| Bend zones meeting at a corner | Automatic development follows the selected corner rule. On a fixed dieline, overlapping half-zones, insufficient material or inconsistent mappings across a construction edge produce a model diagnostic |
| Thickness 400 nm, fold angle 180° | An explicit width of 628 nm gives a negative inside radius and fails. At 629 nm the inside radius is positive and construction succeeds |
| Multiple paths around a closed loop | Compare accumulated displacements in the flat layout, then positions and rotations in the folded model |

## Model and assembly checks

The [model tests](../../tests/model.rs) read vertices, normals, texture coordinates and embedded images from the GLB. They convert positions from meters to millimeters before comparing surfaces and tangents.

Front and reverse use [flat atlas coordinates](../engine/ir.md#atlas-coordinates). Hole walls face into the opening. Each side of a slit has a wall, and the material stays continuous across a join. If single-precision vertices cannot distinguish the two surfaces, the build reports a loss of precision and preserves the previous model.

The [assembly tests](../../tests/fit.rs) check projection, orientation and clearance on the flat portions of faces. The board carton leaves 0.10 between the tuck tabs and back panel and 0.10 between the dust flaps and end flaps. The glue flap and top panel cover the entire glue zone with an adhesive thickness of 0.05.

The reverse of the separate seal attaches to the back panel and right end flap with 0.04 of adhesive.

| Change | Expected diagnostic |
| --- | --- |
| Swap inner and outer layers, allow only edge contact, or extend glue across a hole or into a bend zone | Clearance, projected overlap or glue coverage fails |
| Reference an unknown part or the seal itself in `fit.contact` | Evaluation rejects the reference before the model is built |
| Give the seal an incorrect face index, reverse its normal or exceed the contact distance tolerance | The model diagnostic identifies the sheet and face on each side |
| Remove explicit assembly checks and set the fold between faces 5 and 7 to 88° | Carton faces 2 and 7 intersect |
| Remove explicit assembly checks and move the seal inward by 0.09 toward the back | Carton face 2 intersects seal face 0 |

Assembly failures leave the published GLB untouched. These checks apply to the specified static pose.
