# PM projects and exports

## Build two sizes

Save the following as `sizes.pm` beside [card.pf](../assets/card.pf). Each entry evaluates the same file with its own inputs.

```pm
entry Small "card.pf"
entry Large "card.pf"
  w = 55mm

export small from Small.card
export large from Large.card
export die from Large.card
  take paths
export combined from Large.card
  take art cut crease
  map cut layer "Outline" spot "Knife"
```

```sh
prtm check sizes.pm --json
prtm build sizes.pm --plan --out project --json
prtm build sizes.pm --out project --json
prtm build sizes.pm --export combined --view proof --out proof --json
```

Expect 80 × 50 and 110 × 50 mm trims. `small.pdf` and `large.pdf` contain the artwork. `die.pdf` contains the large card's lines. `combined.pdf` carries artwork, cut and crease. The last command renders the encoded PDF pages to PNG.

## Select design content

- A project has at least one `entry`. Optional indented inputs assign scalar literals. For a document with extra dependencies, declare `typst "book.typ"` and indent `inputs ["copy.typ"]` or `fonts ["font.ttf"]` below it.
- Each `export NAME from ENTRY.GROUP` selects one PF output group. Add `part body` to choose a stable instance. Multiple exports can share a design. When exports are declared, only those files are produced.
- `take` selects a union of `art`, `marks`, `paths`, `masks`, `frames`, `all` or concrete mark kinds. Omission selects artwork. Check spelling if a kind, mapping or entire export has no match.
- `files group` produces `NAME.pdf`. `files item` produces `NAME/KEY.pdf` for each selected member. Use portable filenames. See [file rules](pages.md#file-rules).
- For eligible background fills, grant extension with `draw.bleed(base)` and set `bleed 3mm` in each relevant export. `margin 1mm` adds space around the page without extending paint.

## Encode technical content

| Intent | Export option |
| --- | --- |
| Include all technical marks with artwork | `take all` |
| Emit a glue area | `take glue` with optional `map glue layer "Tabs" spot "Adhesive"` |
| Map a custom foil application | `map gild process "Structural.FoilStamping"` |
| Specify one plate | `map cut process "PlateMaking.Cutting" colorant "Cyan"` |
| Export a single coverage on each selected item | `take scratch` and `format mask-pdf` on separate lines |
| Export one complete material assembly | `format glb` alone |

Technical marks in ordinary and PDF/X-4 files use processing layers. Keep technical spots distinct from artwork inks. Use closed contours for structural areas. When the corresponding standard category is unknown, choose an explicit coverage file for a mask or request a verified mapping. See [marks and checks](production.md).

## Select PDF/X-4

Place an authorized local output profile at `profiles/press.icc` and save this as `exchange.pm`.

```pm
entry Card "card.pf"
profile press "profiles/press.icc"
export folded from Card.card
  take all
  format x4 press
```

Run `prtm build exchange.pm --out exchange --json`. Compare `profile_sha256` with the requested ICC bytes. Check embedding, technical layers, tags, fonts and page boxes. State which properties were checked and any independent validation still needed. Keep the specialist's output profile and proof local.
