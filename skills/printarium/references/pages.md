# Pages and sheets

## Start with a reader

Save `emit reader = art.pages("book.typ")` in `reader.pf`. For an existing PDF use `art.pages("book.pdf")`. Keep the source file inside the project and run `prtm build reader.pf`. Each page is a Graphic. Declare extra Typst inputs and fonts in [PM](pm.md).

| Task | PF |
| --- | --- |
| Select pages 2–5 | `pages[1..5]` |
| Insert a blank after the title | `pages[..1] + [frame(pages[0].size, [])] + pages[1..]` |
| Reverse reading order | `reverse(pages)` |
| Repeat one page | `repeat(pages[0], 6)` |
| Place at natural size | `pages[0].layer` |
| Read page boxes relative to trim | `page.trim`, `page.bounds`, `page.bleed` |

Use a Part for a material sheet, a creased cover or finishing marks.

## Impose a booklet

Save this as `book.pf` beside a self-contained `book.typ`. Start with equal-size pages in reading order and keep any separate cover outside the body count.

```pf
from std.binding import saddle

pages = art.pages("book.typ")
emit body = pages
emit sheets = saddle.impose(pages)
```

`saddle.pad(pages)` appends blank pages to reach a multiple of four. For a different blank position, insert the blank before imposing. `saddle.order(n)` returns zero-based pairs for the padded count. `saddle.impose_with_creep(pages, 0.1mm)` shifts content towards the fold by 0.1 mm per sheet from the outside in.

For a square spine use `from std.binding import perfect`. Supply a measured width to `perfect.cover(pages[0].size, 5mm)` or use `perfect.spine(len(pages), 0.1mm)` with one leaf's thickness.

## File rules

Save this as `Printarium.pm`.

```pm
entry Book "book.pf"
export reader from Book.body
export imposed from Book.sheets
export separate from Book.sheets
  files item
```

Each export defaults to `take art` and `files group`. A split export pairs each item's printed sides under one key. Each front precedes its reverse. Empty graphic frames stay in place. Unprinted physical sides without selected marks contribute no page. Reorder pages in PF.

For 32 A5 pages, expect a 32-page reader and 16 sides at 296 × 210 mm. Inspect `files[].pages[].placements[].source_page` in pairs. Check 32/1, 2/31 and the centre 16/17. Compare rendered halves with the reader. Use [output checks](outputs.md) for covers, finishes and folded inserts.
