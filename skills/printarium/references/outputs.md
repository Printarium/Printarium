# Output checks

## Read the result

Read `schema`, `phase` and `ok` in `printarium.result/3`. A check validates source declarations. A plan resolves real items and paths without publishing. A pending variable record can be supplied at build time.

For an export or review, confirm `ok` and `published`. Resolve `root` from the working directory and join `files[].path`. Check byte counts and SHA-256. In a ZIP, match each path to a member. Resolve source review files under the view's `prefix`.

| Artifact | Read back |
| --- | --- |
| [Starter](../assets/card.pf) | 80 × 50 mm TrimBox, crease at x = 40 mm, Black and Lake Blue artwork, independent Cut and Crease layers |
| Collected pages | Match group, zero-based item, part and side against the emitted order. Check `placements` and `trim_mm` for each page |
| Paired sides | Match physical sides by source identity. Page numbers start at 1. Align by TrimBox, allowing for margins |
| PDF/X-4 | Compare `format`, Info and XMP identifiers, embedded profile bytes and nested MediaBox, BleedBox and TrimBox |
| Processing steps | Match `bindings` with layer names, technical spots and `GTS_Metadata`. Compare repeated tile keys with `tiles` |
| Finishes and codes | Check coverage, frame and quiet zone. Decode printed symbols against the local record |

## Inspect the starter

Run these beside the sample `card.pf` and `Printarium.pm`.

```sh
prtm build card.pf --view proof --json
prtm build card.pf --view plates --json
prtm build card.pf --view model --json
prtm build --export card --view proof --out rendered --json
```

- The design proof overlays the cut and crease. Check registration and reading direction. The export proof renders the final encoded PDF as PNGs.
- Inspect exact names under `views[].data.sides[].plates`. Black pixels indicate full ink, white an empty plate. Process masks remain independent.
- `model.glb` uses meters with Y up. PF millimeters (x, y, z) map to (x, z, −y) / 1000. Inspect pose, thickness and the zero-thickness flag.

From the skill directory run `node scripts/measure-model.mjs "ABSOLUTE_PATH_TO_MODEL.glb"` with [measure-model.mjs](../scripts/measure-model.mjs). Each sheet's `size_mm` follows PF X, Y and Z, rounded to 0.001 mm. The starter returns `[40, 50, 40]`. Rotating the part changes its world-axis bounds.

## Trace a failure

- Exit 1 supplies `diagnostics[]` with one-based Unicode scalar positions and an exclusive end where available. Exit 2 gives command usage on stderr.
- For an unembedded font in an imported PDF, inspect nested drawings and re-export with embedded fonts. Compare text and render both versions at the same resolution.
- Preserve manual output edits. Import a revised PDF with `art.pages` and publish to a fresh `--out`. Inspect `changes` and verify the previous build remains intact on failure.
