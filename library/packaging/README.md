# Packaging library

The [PF library](../README.md) includes a sleeve with four panels. Supply the panel width, side depth and sleeve length to size the flat blank.

## Rectangular sleeve

[sleeve.pf](sleeve.pf) defines a generic sleeve open at both ends. Its `blank(width, depth, height): Blank` function takes three positive lengths. Width and depth define the cross section. Height runs along the axis between the openings.

The model uses ideal folds in zero-thickness material. The free edges meet in a butt seam. The dimensions exclude glue flaps, material thickness, corner radii and assembly allowances.

Save this as main.pf. The `std.` prefix selects a module bundled with prtm. For a local variation, copy [sleeve.pf](sleeve.pf) beside main.pf and write `import sleeve`.

<!-- example sleeve/main.pf -->

```pf
from std.packaging import sleeve

body = sleeve.blank(width = 60mm, depth = 20mm, height = 90mm)
emit [part(body)]
```

Run these commands from the project root. The check command analyzes the entry and its imports. Each build verifies the geometry needed for the selected view.

```sh
prtm check main.pf
prtm build main.pf --view tool
prtm build main.pf --view model
```

The flat layout starts at the lower left. From left to right, faces 0 through 3 form the front, right, back and left panels. Their widths are 60, 20, 60 and 20 mm.

| Check | Expected result |
| --- | --- |
| Dieline | The tool PDF TrimBox measures 160 × 90 mm. Three full-height creases lie at x = 60, 80 and 140 mm |
| Model | The GLB cross section measures 60 × 20 mm. The front panel stays fixed and the back panel lies at z = −20 mm in PF coordinates. The butt seam has no fourth crease |
| Change the depth to 25 mm | The flat width becomes 170 mm and the creases move to x = 60, 85 and 145 mm |
| Set the width to 0 mm | The length passes type checking. The build fails and preserves the last published files |

## Adding a structure

1. Give each structure a descriptive PF filename and use parameters for dimensions. Return a `Blank` so the caller can supply artwork, marks and checks through `part`. Start private helper names with `_`. Leave the entry’s bindings and `emit` statement to the caller.
2. Document the module here with its purpose, parameters, dimension references, face numbers and limitations. List the relative paths of any files that callers need to copy. Artwork and branding stay in the product project.
3. Include a runnable example with dimensions that readers can verify independently. Show a change in size and an invalid input. For thick stock, tuck tabs or glue flaps, explain how to check bend radii, layer clearance and bonding areas.

See [Parts and assembly](../../docs/pf/physical.md) and the [contribution guide](../../CONTRIBUTING.md).
