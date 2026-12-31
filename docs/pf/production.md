# Varnish and a reserved code area

The left panel of a folding card carries a black disk under clear varnish. The right panel reserves a 20 mm square for a QR code. This example exports the artwork, cut and crease paths, varnish coverage and code position in different combinations.

[Add a mark](#add-a-mark) · [Export combinations](#export-combinations) · [Check a reserved area](#check-a-reserved-area) · [Print the code or reserve its frame](#two-ways-to-mark-a-code)

Save the [card example](../../tests/fixtures/coding.pf) as `coding.pf`.

```pf
sun = disk(point(28mm, 39mm), 11mm)
zone = rect(point(80mm, 21mm), size(20mm, 20mm))
guard = paper.outset(zone, 1mm)
base = part(bifold(size(60mm, 60mm)), front = [fill(sun, color.black())])

gloss = finish.varnish(sun, id = "sun-gloss")
serial = code.later("serial", zone, field = "item_uri", format = code.qr())
ready = paper.add(base
  marks = [step.after(serial, gloss), gloss]
  checks = [
    rule.no_ink(guard, before = serial)
    rule.no_varnish(guard, before = serial)
  ]
)
emit [ready]
```

```sh
prtm build coding.pf --out review/card --json
prtm build coding.pf --view proof --out review/proof
```

Open the [exported files](../guide/outputs.md) in `review/card`. Measure from the lower-left corner of the trim.

| Source | What to measure |
| --- | --- |
| `coding.pdf` | A disk of radius 11 mm at (28, 39) mm on Black |
| `coding-marks.pdf` | A 120 × 60 mm outline with one crease at x = 60 mm, a full-coverage varnish disk and a code frame |
| `files[].pages[].bindings` in the JSON result | Find the frame for `item_uri` from (80, 21) to (100, 41) mm |

## Add a mark

Use `paper.add` to append artwork, marks or checks to an existing part. The card has two marks, `gloss` and `serial`. Both appear once in `marks`.

| Function | Geometry | Meaning |
| --- | --- | --- |
| `tool.trace` | One or more directed paths | Centerlines with a named purpose, such as perforation |
| `finish.cover` | A coverage value | A mask with a recipe and optional ID |
| `code.later` | A rectangular frame and angle | A position and data field. The artwork stays clear of placeholder marks |

Independent marks can have the same recipe. For two areas of varnish that should share a single grayscale mask, combine the coverage with `finish.union` and give the result to `finish.cover("varnish", coverage)`. Use separate marks when you need individual identities.

`step.after(serial, gloss)` states an assumption for local checks. The reserved area must still be clear when the varnish is present. Reordering the two array elements leaves that dependency intact. Referenced marks need unique IDs on the part. A missing predecessor, duplicate ID or cycle stops the build. These dependencies do not schedule work or determine which files to export.

## Export combinations

Save this as `card.pm` beside `coding.pf`. The single unnamed PF group takes its name from the file stem, `coding`.

```pm
entry Card "coding.pf"
export combined from Card.coding
  take all
export overlay from Card.coding
  take cut varnish
  map cut layer "Die" spot "CutContour"
export coat from Card.coding
  take varnish
  format mask-pdf
export positions from Card.coding
  take frames
```

```sh
prtm build card.pm --out review/exports --json
```

| File | What it contains |
| --- | --- |
| `combined.pdf` | Artwork, crease, cut, varnish and QR position layers on the same page |
| `overlay.pdf` | Just the cut and varnish layers. The die has a custom layer name |
| `coat.pdf` | A grayscale mask. Black means full coverage. The mask contributes no ink to the Black plate |
| `positions.pdf` | The code frame by itself |

Use `take` to select a category or recipe. `format mask-pdf` needs a single selected mask per item. `take frames` can include several code frames with distinct IDs. In `files[].pages[].bindings`, each technical layer in a layered PDF has an ISO 19593-1 processing step.

| PF geometry | Default processing step |
| --- | --- |
| Cut, slit, crease and fold paths | `Structural.Cutting`, `Structural.Creasing` or `Structural.Folding` |
| Glue, foil and embossing areas | `Structural.Gluing`, `Structural.FoilStamping` or `Structural.Embossing` |
| Ink named `White`, varnish and primer | `White`, `Varnish` or `Primer` |
| `code.later` frame | `Positions.CodingMarking` |

For a custom recipe, supply a processing step in the [PM export](../guide/projects.md), for example `map uv process "Varnish"`. This sets PDF metadata. The PF check `rule.no_varnish` recognizes the PF recipe `"varnish"` only. Use that recipe for areas the check must cover, then customize their layer and spot names in PM. A grayscale mask needs no processing-step mapping.

Give structural areas their finished contours. Rectangular mask intersections and differences can be resolved into closed paths. Use `code.variable` to print the actual symbol in the artwork.

## Check a reserved area

`paper.outset(zone, 1mm)` adds a 1 mm guard around the frame. Its corners are round and its bounds run from (79, 20) to (101, 42) mm. The code still uses the original 20 × 20 mm frame. After rotation, the frame must fit the blank’s bounds.

**Try a failing check.** Copy `coding.pf` to `blocked.pf`. Before `emit`, add `dot = disk(point(90mm, 31mm), 2mm)`. Replace the last statement with `emit [paper.add(ready, front = [fill(dot, color.black())])]`.

```sh
prtm check blocked.pf
prtm build blocked.pf --out review/blocked
```

The types pass. The build reports `no_ink` because the new disk falls inside the reserved area. A check sees the final drawing, including layers a caller added later.

With `before`, the checks consider every local order consistent with the stated dependencies. An unrelated varnish pass could run before the code is applied. If it covers the guard, `no_varnish` fails. To apply the coat after coding instead, register `serial` and `step.after(gloss, serial)`.

**Example with a white base.** Save this as `white.pf`. The first check allows only white ink under the symbol. The second requires solid white over the whole frame before coding.

```pf
zone = paper.rect((5mm, 5mm), (20mm, 20mm))
white = color.ink("White", color.rgb("#FFFFFF"))
base = finish.ink(white, finish.solid(zone), under = true)
serial = code.later("serial", zone, "lot", code.qr())
emit [part(paper.flat((30mm, 30mm)),
  marks = [base, serial],
  checks = [
    rule.no_ink(zone, before = serial, except = [white]),
    rule.solid_ink(zone, white, before = serial),
  ],
)]
```

Run `prtm build white.pf --out review/white --json`. The white pass covers the 20 × 20 mm frame. Two 50% hits do not meet the solid coverage requirement. A knockout in the main artwork leaves the earlier white pass in place.

## Two ways to mark a code

| Choice | PF value | Required input |
| --- | --- | --- |
| Reserve the frame | `code.later` returns a Step | Export the field name and frame without a data record. |
| Print the symbol | `code.variable` returns a Layer | Supply one local JSON record for the artwork. The layer keeps its drawing order, clips and transforms. |

Save this entry as `ticket.pf`.

```pf
zone = paper.rect((1mm, 1mm), (20mm, 20mm))
symbol = code.variable("serial", zone, "lot", code.qr())
emit [part(paper.flat((22mm, 22mm)), front = [symbol])]
```

Save `{"lot":"LOT-7"}` as UTF-8 in `record.json`.

```sh
prtm build ticket.pf --record record.json --out review/lot-7 --json
```

The UTF-8 JSON file can be up to 64 KiB. Use one object with unique keys and string values. The selected field must exist and contain a nonempty payload.

The renderer centers the largest square that fits the frame at an integer nanometer module pitch. The QR symbol uses level M error correction with a four-module quiet zone on each side. Dark runs print solid Black. Light areas and the quiet zone leave the underlying artwork untouched.

Read `files[].pages[].variables` in the build result. For this ticket, `modules` is 21 before adding the quiet zone. `size_mm` gives the local frame and `matrix_mm` maps it to the printed side. The build result retains the field name, ID and geometry. The code value appears only in the rendered symbol.

To see the code on the Black plate, run `prtm build ticket.pf --view plates --record record.json`.

[Standard library](standard-library.md) · [Plate values](color.md) · [Assembly checks](physical.md)
