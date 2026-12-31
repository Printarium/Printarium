# Projects and file paths

A PF file describes the design. A PM project names its inputs and the files to export. Each export reads one named group from one entry. A group can appear in any number of exports.

[Example](#build-configuration) · [Syntax](#pm-syntax) · [Selectors](#selectors) · [Fields](#preferences) · [Page order](#collecting-print-pages) · [Typst](#shared-typst-documents) · [Paths](#path-resolution)

## Build configuration

Save this design as `card.pf`. The fill can extend past the cut. The black dot keeps its position and size.

<!-- example projects/card.pf -->

```pf
input width: Length = 80mm
stock = flat(size(width, 50mm))
base = fill(stock.region, spot("Lake Red", "#DE3624"))
dot = fill(disk(point(20mm, 25mm), 7mm), color.black())
emit cards = [instance("pass", part(stock, front = [draw.bleed(base), dot]))]
```

Save this project beside it as `Printarium.pm`.

<!-- example projects/Printarium.pm -->

```pm
entry A "card.pf"
entry B "card.pf"
  width = 90mm
entry Sample "card.pf"
  width = 60mm

export small from A.cards
  bleed 3mm

export large from B.cards
  bleed 4mm
  margin 1mm

export combined from A.cards
  take art cut
  map cut layer "Outer cut" spot "Knife"
```

The three exports produce `small.pdf`, `large.pdf` and `combined.pdf`. The first and last share the 80 mm design. Only `small.pdf` requests bleed from its red fill. The 90 mm card has 4 mm of bleed and a further 1 mm of media margin. The 60 mm sample is available to the review commands.

| Command | Result |
| --- | --- |
| `prtm check` | Check all three entries and the group references |
| `prtm build --plan --json` | Inspect selected files and measurements |
| `prtm build` | Write all three exports under `build/` |
| `prtm build --export small --out test-a` | Write only `test-a/small.pdf` |
| `prtm build --entry A --out both` | Write both exports for A |
| `prtm build --entry Sample --view proof` | Make a design proof of the sample |
| `prtm build card.pf --out standalone` | Use the PF defaults without PM |

## PM syntax

Write one declaration per line and indent its fields consistently. Use `//` for comments. See the [PM grammar](../pf/pm.lark).

| Declaration | Meaning |
| --- | --- |
| `entry A "design.pf"` | Bind a PF file to a name. Each indented `width = 90mm` overrides one declared scalar input |
| `typst "book.typ"` | Authorize additional inputs and fonts for a document |
| `profile demo "lab.icc"` | Name a local ICC resource |
| `export cover from A.jacket` | Project the group `emit jacket = …` from A |

Entry overrides accept literal numbers, lengths, angles, booleans and strings with the PF input's type. Put calculations in PF. Names can be bare words or quoted strings. Quote paths, mapping values and names containing spaces. Entries, profiles and exports each have their own unique names. A PM project has at least one entry. When it has no exports, the compiler applies the [automatic file rules](outputs.md#groups-and-filenames).

## Selectors

Start with the group in `from`. An optional `part body` selects the item named `body`. Use an explicit `instance("body", …)` in PF for a stable key.

`take` selects a union. For example, `take art cut crease` includes the artwork and both kinds of line. A mark selected twice appears once. Word order never changes the page sequence.

| Key | Selected content |
| --- | --- |
| `art` | Visible artwork, including variable symbols rendered from a record |
| `marks` | All technical marks |
| `paths` | Cut, crease and other traced paths |
| `masks` | Coverage areas such as glue, white and varnish |
| `frames` | Positioning frames, including reserved code areas |
| `all` | Artwork and all marks |
| A specific kind such as `kisscut` | Marks of that kind, across the selected items |

A broad category can miss individual items. Every specific kind and every `map` must match somewhere in the selected result. An unknown part or an entirely empty explicit export fails. Reserve the category words for selectors when naming custom marks.

## Preferences

Each export has its own fields. An option in one export has no effect on another.

| Field | Default and accepted values |
| --- | --- |
| `part` | All group members, or one item key |
| `take` | `art`, or one or more space-separated selectors |
| `files` | `group` collects pages. `item` splits by item |
| `format` | `pdf`, `x4 PROFILE`, `mask-pdf` or `glb` |
| `map KIND` | Override technical `layer`, `spot`, `process` or plate `colorant` with quoted values |
| `bleed` | No added bleed. A nonnegative length requests verifiable coverage on artwork |
| `margin` | Extra space outside the media bounds. Tool strokes reserve clearance at the trim edge |

A positive `bleed` may extend an eligible solid fill wrapped in `draw.bleed`. Supplied artwork can already include bleed. Ink strictly inside a rectangular cut needs no edge extension. Inspect `pages[].bleed` for the amount and evidence. Margin increases the page area without extending paint.

### PDF format and processing steps

A PDF containing technical marks uses [processing steps](outputs.md#processing-steps) automatically. To request PDF/X-4, provide a compatible ICC file and add a named profile and export to the project.

```pm
profile press "output.icc"
export exchange from A.cards
  take art cut
  format x4 press
```

`format mask-pdf` produces coverage pages with black for full coverage. Select exactly one mask per included item. Artwork, paths, frames and technical mappings are incompatible with this format. `format glb` exports a complete material group with its poses. Omit all other export options for GLB.

## Collecting print pages

Within a group, the PF item order is preserved. Each included front precedes its reverse. A graphic frame with no paint remains a page. An unprinted physical side with no selected marks contributes no page. A technical-only file can therefore have fewer pages than its artwork. Use the [page map](cli.md#following-a-page) to align them.

Use PF to reorder or combine pages before `emit`. See [a worked example](outputs.md#delivery).

## Shared Typst documents

Use `art.pages("book.typ")` for a self-contained document. For additional inputs and fonts, add a declaration using the same source path.

```pm
typst "type/layout.typ"
  inputs ["type/grid.typ", "type/copy.typ"]
  fonts ["arial.ttf", "arialbd.ttf"]
```

Each field is optional. List all transitive inputs relative to the project root. The full build loads font files in order before the embedded fonts. Use filenames with `.ttf`, `.otf`, `.ttc` or `.otc` extensions. Set `PRINTARIUM_FONTS` to the absolute path of the font directory. On Windows it defaults to the system Fonts directory. [Single-page fragments](../pf/graphics.md) use their own input lists and embedded fonts.

## Path resolution

| Reference | Base directory |
| --- | --- |
| Command-line files, `--out` and `--record` | Working directory |
| `std.` imports | [PF library](../../library/README.md) embedded in prtm |
| Other PF imports, artwork and fragment inputs | Directory of the declaring PF module |
| Entry, profile, shared document and its declared inputs | Directory of the selected PM file |
| Typst reference | Directory of the referencing Typst file, within authorized inputs |

When `cards/card.pf` uses `from .. import geometry` to load `geometry.pf`, put `entry Card "cards/card.pf"` in the root PM file. A standalone invocation on `cards/card.pf` makes `cards/` the root and cannot reach the parent file. See [PF imports](../pf/language.md#imports) for dotted module names and aliases.

## Portable filenames

Use relative UTF-8 paths with forward slashes within the project root. Source paths cannot redirect through symbolic links or junctions. Output names must be single portable components. The publisher checks the complete file list for duplicates, case and Unicode normalization collisions, and conflicts between files and directories.

Avoid trailing periods or spaces, control characters, `<>:"\|?*`, the private `.prtm` directory and reserved device names such as `CON`, `AUX`, `COM1` and `LPT1`. Design keys and ink names keep their spelling.
