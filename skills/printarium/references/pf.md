# PF design

## Prepare an entry

Start with [card.pf](../assets/card.pf). Its two 40 × 50 mm panels share one marked crease. Setting `w` to `35mm` and `h` to `45mm` gives a 70 × 45 mm flat and 35 mm folded depth.

1. Put imports first. Write `import marks` for `marks.pf`, `import tools.marks as m` for `tools/marks.pf` or `from .. import geometry as g` for the parent directory. Use `from std.layout import align` for the bundled module or `from std.layout.align import fit` to call `fit` directly. Each dotted component must be a PF identifier. Local imports and artwork resolve relative to their declaring file within the root. Keep forward slashes in quoted artwork paths.
2. Declare typed inputs and functions. Use `double(n: Int): Int = n * 2` for a single expression. Indent a longer function body and return its final expression. Modules expose names without an initial underscore.
3. Bind geometry and artwork with `name = value`. Use `require condition, "message"` for a design constraint. A `for` expression produces an array. Its upper range bound is exclusive.
4. End with `emit cards = [card]` or multiple named groups. Each must be a nonempty array of graphics or a nonempty array of parts. See [pages and sheets](pages.md).

## Choose the geometry

| Input | Construction |
| --- | --- |
| Rectangular piece | `flat(size(80mm, 50mm))` |
| Two panels at 90° | `bifold(size(40mm, 50mm))` |
| Shaped piece | `blank(outline, holes = [eye])` with closed regions |
| Fixed pattern | `form.fold(regions, joints)` to keep the specified cut and fold geometry |
| Physical panels | `develop(panels, seams, thickness, radius)` using `panel` keys and `hinge` or `crease` |
| Existing pattern in a new pose | `form.pose(stock, [(0, 1, 0deg)])` |

Use `face(stock, "back")` to address a named panel, `locate` for a local point and `on` for a local layer. For assembly, name and place instances with `instance("body", body, pose)`. Use `contact(localFace, bodyInstance, "back", separation)` to check the gap to another part.

## Draw the sides

Pass ordered arrays to `front` and `reverse`. A front point at x aligns with `xmin + xmax - x` on the reverse. Draw reverse content as read from that side. A box's back panel may still print on the sheet's front.

- Use `color.black()` or `spot("Lake Blue", "#12659A")` for ink separations. The RGB alternate controls the spot's preview. Preserve exact ink names.
- Wrap a suitable solid fill in `draw.bleed(base)` and request a length in [PM](pm.md). Keep text and important details inside the trim.
- Place a graphic with `at(graphic.layer, point(x, y))`. Use `art.typst` for one Typst fragment and `art.pages("book.typ")[1]` for the second page.
- For mixed labels, construct `tile` values with local sides and marks. Pass `place("a", label, point(x, y))` values to `part(stock, placed = positions)`. Keep an empty slot empty in the PF coordinates. Read the resulting `tiles` and `bindings` for each page.

## Reproduce a measured design

Keep the original flat pattern at 1:1. Record the source of each dimension. If the folded model disagrees with a measured pattern, use a separate entry to explore estimated fit. Compare cuts and creases in millimeters relative to each TrimBox. Resolve thickness, bend radius and corner relief before relying on fit checks.

In a checkout, see `docs/pf/standard-library.md` for signatures, `docs/pf/physical.md` for bends and `library/README.md` for reusable structures. Verify all affected entries after a shared change.
