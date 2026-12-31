# Marks and checks

| Design element | PF representation | Export |
| --- | --- | --- |
| Artwork | Layer in `front` or `reverse` | `take art` |
| Cut, coating, glue or reserved frame | Technical mark in `marks` or cut from the blank | `take marks`, a geometry category or selected kind |
| Clearance, coverage or fit | Check in `checks` | Diagnostic on failure |

Reuse the same region for `mask("glue", zone)` and `bond(inner, outer, zone, 0.05mm)`. The bond check expects two faces of one part. Use `finish.union` to combine regions in one mask and `finish.level` for partial coverage.

## Reserve a frame for later coding

Save this as `coding.pf`. A varnish mask covers the black disk. A 20 × 20 mm frame reserves the later code and its 1 mm border.

```pf
sun = disk(point(28mm, 39mm), 11mm)
zone = rect(point(80mm, 21mm), size(20mm, 20mm))
guard = paper.outset(zone, 1mm)
serial = coding("item_uri", zone)
card = part(
  bifold(size(60mm, 60mm))
  front = [fill(sun, color.black())]
  marks = [mask("varnish", sun), serial]
  checks = [
    rule.no_ink(guard, before = serial)
    rule.no_varnish(guard, before = serial)
  ]
)
emit cards = [card]
```

Save `coding.pm` beside the design.

```pm
entry Run "coding.pf"
export combined from Run.cards
  take all
export locations from Run.cards
  take frames
```

Run `prtm build coding.pm --out coding --json`. Inspect the varnish and `Positions.CodingMarking` bindings on the front. The separate positioning PDF retains the same trim and reports the field and frame. It contains no sample payload. A mark's array index alone cannot prove an operation sequence.

## Print the symbol now

Save this as `ticket.pf`.

```pf
zone = rect(point(1mm, 1mm), size(20mm, 20mm))
symbol = code.variable("serial", zone, "lot", code.qr())
emit tickets = [part(flat(size(22mm, 22mm)), front = [symbol])]
```

Save `{"lot":"LOT-7"}` as UTF-8 `record.json`. Use one JSON object up to 64 KiB with unique string keys and nonempty string values for referenced fields.

```sh
prtm build ticket.pf --record record.json --out lot-7 --json
prtm build ticket.pf --record record.json --view plates --json
```

The QR prints on Black. Light modules and the four-module quiet zone leave underlying artwork visible. Clear the frame in the design. Check `files[].pages[].variables` and compare the decoded symbol with the local record without exposing the payload.
