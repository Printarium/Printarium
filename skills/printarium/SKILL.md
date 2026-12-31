---
name: printarium
license: MIT
description: "Design, edit and verify Printarium PF (.pf) designs and PM (.pm) export projects with prtm. Use for books, multipage PDFs, Typst, imposition, labels, packaging, folding cards, dielines, PDF/X-4, ISO 19593-1 processing steps, ink separations, variable QR codes and folded GLB models."
---

# Printarium

Check `prtm --version` and `prtm build --help`. These examples use the native PF syntax and PM `export` declarations. In a source checkout build with `cargo build --locked` and run `target/debug/prtm` (`.exe` on Windows). Add `--all-features` for Typst.

## Choose the entry

- For a standalone PF, pass the file to `check` and `build`. Its directory is the project root.
- For a PM project, run `prtm check --json` beside `Printarium.pm` or pass the desired `.pm` file. Inspect its entries, document inputs, profiles and exports.
- For an existing piece, preserve dimensions, ink names, source references and design keys. For a new two-ink card, copy [card.pf](assets/card.pf) and [Printarium.pm](assets/Printarium.pm) to a fresh directory.

## Read by task

| Task | Reference |
| --- | --- |
| Panels, bends, artwork, reusable functions and assembly | [PF design](references/pf.md) |
| Reader pages, imposition, cover and file order | [Pages and sheets](references/pages.md) |
| Glue, varnish, protective areas and QR codes | [Marks and checks](references/production.md) |
| File selection, layer names, PDF/X-4 and ICC | [PM exports](references/pm.md) |
| Readback, separations, GLB measurements and diagnostics | [Output checks](references/outputs.md) |

## Build the starter

```sh
prtm check --json
prtm build card.pf --plan --json
prtm build card.pf --json
prtm build --out layered --json
```

The standalone build produces independent `card.pdf` and `card-marks.pdf` files. The PM project puts the artwork and technical layers in `layered/card.pdf`. Inspect the plan and read back the requested files before reporting their paths and measurements. Use a separate `--out` for a subset or experiment. Preserve manual edits. Keep records, profiles and artwork local unless sharing is authorized.
