# From a flat sheet to a folded shape

A `Blank` describes a piece of material in its flat layout. Each face occupies a region of the sheet. A join identifies the shared edge where two faces meet. Use `part` to add artwork, marks and checks.

Start with [a folding card](../../README.md#your-first-folding-card) for an ideal hinge. For a custom blank, pick a function based on the measurements you have.

| Starting point | Function | What stays fixed |
| --- | --- | --- |
| [Existing dieline](#starting-from-a-dieline) | `form.fold` | Flat contours and crease positions |
| [Finished panel dimensions](#starting-from-finished-dimensions) | `develop` or `form.develop` | Dimensions measured to the virtual corners |
| [A different opening angle](#placing-artwork-and-changing-the-pose) | `form.pose` | Developed blank, crease locations and bend widths |

See the [function signatures](standard-library.md#form--flat-material-and-spatial-mapping) and [assembly checks](#static-assembly).

## Describing a sheet

### Contours and holes

Viewed from the front of the flat sheet, X points right, Y points up, and +Z points toward the reader. The whole sheet shares one origin, which can lie inside or outside the layout. Coordinates can be negative. Spatial transforms use a right-handed coordinate system and column vectors.

Each face occupies one connected region. Face numbers start at zero and follow the order of the regions in the array. The first path is its outer loop and any remaining paths are holes. Each loop is explicitly closed, simple, and encloses a positive area. Holes lie wholly inside the outer loop, separate from each other and at the same nesting level. Normalization makes the outer loop counterclockwise and holes clockwise. Following any loop in its normalized direction keeps the material on the left.

### How edges become cuts

Adjacent faces can share edges. Their interiors are disjoint and their contours run in opposite directions along a shared edge. Edge ownership and joins determine the treatment on the dieline.

| Edge | Dieline | After folding |
| --- | --- | --- |
| Belongs to one face, including outer edges and hole boundaries | One through-cut | Free edge |
| Shared by two faces without a join | One cut along the shared edge | The sides can separate |
| Shared by two joined faces | The line specified by the join, or no line if the mark is empty | Faces connected at the fold angle |

Straight edges are compared in integer nanometers. Printarium splits collinear segments at their endpoints and keeps the source and direction of each piece. Endpoints 1 nm apart remain distinct.

Curved edges match when the complete segments are identical or reversed. For a partial match, split both curves at the endpoints of the overlap. If their bounds overlap and the boundary relationship is ambiguous, the topology check identifies where to subdivide.

### Joins and fold axes

`paper.join(a, b, angle)` connects two distinct faces on the same blank along all their shared edges of positive length. A point of contact alone provides no fold axis. Each pair can have one join. All faces on a blank are reachable through joins. A separate seal has its own part.

A join with a nonzero angle or width uses straight segments on the same line, oriented in the same direction. The axis can cross a hole. In the [perforated folding card](../../tests/fixtures/hinge.pf), a 10 mm diameter hole sits halfway along the axis of a 30 mm tall card. Both faces rotate about one axis. A 10 mm crease runs above the hole and another below it.

A join with zero angle and zero width can also follow a curve. To fold part of a shared edge and cut the rest, divide the faces along auxiliary edges. Unmarked joins at zero angle keep the pieces of each panel coplanar. The auxiliary edges leave the dieline and artwork clear.

## Processing lines and artwork

### Creases, perforations, and slits

The blank supplies through-cuts and marked joins. For independent processing lines, include a `tool.trace` value in the part’s [marks](production.md). A recipe names the mark. Its paths specify the centerlines.

| Source | Purpose | Example |
| --- | --- | --- |
| Join mark | Places a line along each actual shared segment. An empty mark omits the line. | `paper.join(0, 1, 0deg, mark = "crease")` keeps a crease on a flat card |
| Perforation | Locates a tear line. The process determines its pitch. | `tool.trace("perforate", [tear])` |
| Slit | Makes an open cut in one face | `tool.trace("slit", [slot])` |
| Material boundary | Supplies a through-cut automatically | Outer contours, hole boundaries and free cuts between adjacent faces |

A slit lies inside one face. Its endpoints may meet free edges. Slits may intersect at points. Each segment is cut once.

The slits must leave the face connected. For a cut that divides the material into two pieces, describe the pieces as separate faces. For a closed area of removed material, use a hole loop.

### Registering the front and reverse

Draw `front` and `reverse` as read from their respective sides. A carton’s front and back panels usually print on the same side of the unfolded sheet. Put both sets of artwork in `front`.

Let xmin and xmax be the left and right limits of the bounding box of the entire flat sheet. A front point (x, y) corresponds to the following point on the reverse.

```text
M(x, y) = (xmin + xmax − x, y)
```

For a card spanning x = 0 to 60 mm, a hole 8 mm from the left on the front lies 52 mm from the left on the reverse. Use `paper.opposite(blank, area)` to locate the same region on the other side. The reverse page reflects the structure once and keeps its text readable.

[Artwork](graphics.md) can span a fold. [Ink and finish coverage](color.md) are independent. On a glue flap, pass the same region to `finish.cover("glue", finish.solid(zone))` and `fit.bond(3, 4, zone, adhesive)`. The mask specifies where to apply glue. The check verifies the contact area and spacing.

## From design faces to flat material

Material thickness t and inside bend radius r are nonnegative. Through the thickness, the mid-surface lies at z = 0, the front at +t/2, and the reverse at −t/2.

Let B be the flat width of a bend zone. The shared edge is its centerline. Each half of the zone belongs to the original face on that side.

### Starting from a dieline

`form.fold` keeps the input coordinates and crease positions. It takes half the bend width from the existing material on either side of the shared edge. Each axis extends along its line and intersects the material of each face. Holes and slits keep their flat outlines. Free edges inside the zone bend with the face.

The actual shared edge determines the length of the crease. Material parameters determine the bend radius. A join with zero thickness and radius and no specified width behaves as an ideal hinge. Use `form.cylinder` to set the width of each bend individually. This lets you use measured widths, vary the radius from one fold to another, or model a 180° return fold.

The model checks that each half fits, the zones are disjoint, and the two mappings meet continuously at the seam. Where a fold axis crosses other material on the same face, an auxiliary edge can partition the face. For an existing dieline, the contours define any relief cuts needed at corners.

### Starting from finished dimensions

`form.develop` accepts axis-aligned rectangular design faces. The dimensions extend to the intersection of the adjacent reference surfaces, the virtual sharp corner. Face 0 stays fixed. Each face recedes from the corner and a cylindrical bend connects the tangent lines.

Let a be the absolute design angle in radians. The mid-surface serves as the reference surface and keeps its length through the bend.

```text
Neutral radius                 R = r + t/2
Setback on each side           S = R · tan(a/2)
Flat bend width                B = R · a
Adjacent face displacement along the outward in-plane normal = B − 2S
```

The setback rounds to the nearest nanometer. The bend width rounds to the nearest even number of nanometers so the centerline divides it exactly in half.

**Example.** Save this as `board.pf`. Each panel measures 30 × 30 mm to the virtual corner. The black disk is centered on the second panel in design coordinates.

```pf
panels = [
  panel("left", 0mm, 0mm, 30mm, 30mm)
  panel("right", 30mm, 0mm, 30mm, 30mm)
]
board = develop(panels, [crease("left", "right")], thickness = 0.4mm, radius = 0.3mm)
right = face(board, "right")
dot = fill(disk(point(45mm, 15mm), 4mm), color.black())
emit card = [part(board, front = [on(right, dot)])]
```

```sh
prtm build board.pf --json
prtm build board.pf --view model
```

With 0.4 mm stock and a 0.3 mm inside radius, the neutral radius is 0.5 mm. At 90° each side has a 0.5 mm setback. The flat bend width is 0.785398 mm. The second face moves 0.214602 mm toward the first.

| Measurement | Result in flat coordinates |
| --- | --- |
| Trim size | 59.785398 × 30 mm |
| Crease | x = 29.892699 mm |
| Disk center after `on` | (44.785398, 15) mm |

An explicit bend width gives a neutral radius of B / a. In this case, the design angle is nonzero and the width is a positive even number of nanometers. An ordinary zero-angle join keeps its faces coplanar. At 180°, the virtual corner lies at infinity. Use the actual flat dimensions for that return fold.

Translations propagate along joins. Two paths to the same face must give the same total translation. Joins on one side share a setback. The effective length of the bend is the overlap, along the axis, of the original shared edge and the edge segments of both faces after setback.

| Corner option | Treatment at the ends |
| --- | --- |
| `"strict"` (default for `form.develop`) | Keeps the full length of the original shared edge. A diagnostic identifies any join that would require trimming. |
| `"relief"` (default for `develop`) | Trims the edges to their tangent lines and restores the two half zones along the effective shared length. Excess material at the ends is cut away to form a notch. |

Both options retain joins of positive length and disjoint material interiors.

### Placing artwork and changing the pose

The dieline and artwork share flat coordinates. `locate(right, point(45mm, 15mm))` translates the disk center by the offset of the named face. `on(right, dot)` applies the same translation to the entire layer. Both take sheet-wide design coordinates. For numbered faces use `form.point` and `form.place`. A background that spans several faces can follow `blank.region` directly.

To open the example flat, pass `form.pose(board, [(0, 1, 0deg)])` as the first argument to `part` and rebuild the model. Changing the current angle leaves the design angle, bend width and crease position intact.

When the stock has thickness, any nonzero bend needs a positive inside radius. If increasing the angle at the same width would collapse the inner surface, the model check names the join.

## Static assembly

### Root face and rotation

Face 0 is the root. Use `instance("body", body, pose = placement)` to position the part in an assembly. The pose (O, X, Y) places the flat origin at point O in space. X and Y give the directions of the two flat axes. Each vector length must be within 10⁻¹² of 1, and the absolute dot product must be at most 10⁻¹².

Printarium normalizes X, orthogonalizes Y against it, and normalizes Y. The root transform is W₀(p) = O + [X Y X×Y]p.

For a join a → b, the axis A → B follows the normalized boundary of face a. A positive angle rotates about this axis by the right-hand rule. The ideal hinge transform H moves the axis to the origin, rotates, then moves it back. Traversal in the opposite direction uses the inverse transform.

```text
H = T(A) · R((B−A)/|B−A|, θ) · T(−A)
W_b = W_a · H
W_a = W_b · H⁻¹
p_world = W_i · (x, y, 0, 1)
```

### Positions within a bend zone

For a zone of width B, E is the unit vector along the oriented axis. U is the in-plane unit normal pointing from a toward b, and N is the front normal, with E×U = −N. Measure distance s along the mid-surface from the tangent line on side a. The current total angle θ is in radians.

```text
Curvature                k = θ / B
Angle traversed          φ = k · s
Mid-surface displacement   = U · sin(φ)/k + N · (cos(φ)−1)/k
Front normal               = N · cos(φ) + U · sin(φ)
```

Add the distance along the axis and the thickness offset along the new normal to obtain the spatial position of a material point. When θ is zero, the mid-surface displacement is U · s and the normal remains N. The position and tangent at the end of the arc determine the pose of the adjoining face.

### Loop closure

The model traverses faces breadth-first from the root. It visits neighbors in ascending index order and assigns a pose when a face first enters the queue. For each remaining join, it computes the pose once more from the lower to the higher face index and compares the two paths.

| Difference | Measurement | Tolerance |
| --- | --- | --- |
| Rotation | Angle of the relative rotation in the range 0° to 180° | 0.000001° |
| Translation | Euclidean distance between the two positions of the lexicographically smallest (x, y) among all shared edge endpoints | 0.000001 mm |

A face can rotate about an endpoint while that point stays fixed, so the checks measure both differences independently. If either exceeds its tolerance, the diagnostic lists both paths and their errors. The dieline and artwork views use the flat geometry directly.

### Mesh and seams

Each face is meshed over its local material region. Both halves of a bend zone share a mid-surface mapping. Free cut edges and hole walls connect the front and reverse. Material continues across joins.

Bend zones are subdivided along tangent lines and by angle. The angular step is at most 5° and the target chord error on the outer surface is 0.004 mm. Subdivision points snap to the nearest nanometer grid point. Insufficient precision produces a mesh diagnostic. Textures use the original flat point to compute [atlas coordinates](../engine/ir.md#atlas-coordinates).

### Clearances, adhesive, and seals

Assembly checks use the flat sections in the folded pose. The front normals of the faces point in the same direction and the projections overlap over a positive area. Distances are measured between material surfaces with a tolerance of 0.000001 mm.

| Check | Surfaces | Requirement |
| --- | --- | --- |
| fit.gap | Front of the inner face and back of the outer face on one part | Signed clearance meets the specified minimum |
| fit.bond | Two faces of one part | The flat sections cover the entire glue zone and the clearance equals the adhesive thickness |
| fit.contact | Reverse of the local face and front of a face on another named part | Clearance equals the specified separation |

The [tuck carton and seal](../../tests/fixtures/carton/board.pf) use 13 faces and 12 joins for the body. The tuck tab clears the back panel by 0.10 mm. The adhesive on the glue flap is 0.05 mm thick. On the seal, `fit.contact(0, "body", 2, 0.04mm)` checks the separation from the back panel. A second contact checks the right end flap. Reordering the parts in `emit` preserves both references.

### Interference

For material of positive thickness, the model checks distinct faces in the specified pose, including faces on different parts. Each mesh triangle contributes six front and reverse vertices forming a convex hull. A bounding-box test discards separated regions. A separating-axis test checks the remaining pairs.

Surfaces may touch. If penetration exceeds 0.000001 mm, the diagnostic lists the sheet and face indices of both surfaces.

## Scope of the model

Divide a sheet into faces along the cuts and fold axes. Keep their flat regions disjoint. Once the root pose and the angles at all joins are known, the model places each face and checks that closed loops meet.

Where a curve and a fold axis cross between nanometer grid points, split the curve at a nearby grid point or move the face boundary. A row of narrow panels can approximate a cylinder. For radius R and central angle α per panel, the cross-sectional chord error is R · (1 − cos(α/2)).
