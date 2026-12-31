# Printarium manual

[Install Printarium](guide/install.md) · [Build your first folding card](../README.md#your-first-folding-card) · [Illustrated guide](guide/install.md#illustrated-guide)

## Choose a starting point

| I want to… | Start here |
| --- | --- |
| Print a single drawing or a multipage PDF | [Graphics and page boxes](pf/graphics.md#pdf-pages) |
| Set text in Typst and use it in a design | [Single-page fragments](pf/graphics.md#single-page-fragments) or [complete documents](pf/graphics.md#multipage-documents) |
| Lay out a book in reading order and on sheets | [Pages and sheets](../README.md#pages-and-sheets) and [the guide’s source](https://github.com/Printarium/Printarium-Pack/tree/main/book) |
| Fit labels on a duplex sheet | [Grids and page turns](../library/README.md#grids-and-duplex-sheets) |
| Cut and fold a piece of board | [Parts and assembly](pf/physical.md) and [sleeve dimensions](../library/packaging/README.md) |
| Add varnish, glue or a QR code | [Production steps and checks](pf/production.md) |
| Inspect a spot plate or a knockout | [Color and separations](pf/color.md) |
| Deliver multiple editions | [Project configuration](guide/projects.md) and [file names](guide/outputs.md#groups-and-filenames) |
| Prepare files for a printer | [PDF/X-4](guide/preflight.md#pdfx-4), [processing layers](guide/outputs.md#processing-steps) and [export options](guide/projects.md#preferences) |

[![Pages 16 and 17 of the Printarium User Guide meet on the last imposed side](https://raw.githubusercontent.com/Printarium/Printarium-Pack/main/docs/centre.png)](https://github.com/Printarium/Printarium-Pack/tree/main/book)

## Writing PF

Use one PF file until parts of the design need to be reused. Extract shared functions into a module and declare the values that differ between editions as `input` parameters. Keep the page artwork in the PF or Typst source and the export requests in `Printarium.pm`.

| Reference | What it covers |
| --- | --- |
| [PF language](pf/language.md) · [Grammar](pf/grammar.lark) | File structure, expressions, functions, types, units and evaluation |
| [PF standard library](pf/standard-library.md) | Built-in functions, their signatures, default arguments and fields |
| [Bundled modules](../library/README.md) | Import paths, placement, imposition, binding and packaging |
| [PM syntax](guide/projects.md#pm-syntax) · [Grammar](pf/pm.lark) | Entries, selectors, [fields](guide/projects.md#preferences) and precedence |

## Using prtm

- [Command line](guide/cli.md) covers arguments, exit codes and the [JSON result](guide/cli.md#json-results-for-check-and-build).
- [Editors](guide/editors.md) covers completion, snippets and the language server. The [Codex skill](../skills/printarium/SKILL.md) includes task references and a starter project.
- [Build outputs](guide/outputs.md) maps a design to files, review views and ZIP members. [Preflight](guide/preflight.md) explains the print conditions that affect them.

## Implementation and verification

[Build from source](engine/build.md) · [Contributing](../CONTRIBUTING.md)

| Reference | Topics |
| --- | --- |
| [Compiler architecture](engine/architecture.md) | Entry selection, static analysis, evaluation, typesetting and publication |
| [Intermediate representation](engine/ir.md) | Design values, derived geometry, coordinates and texture mapping |
| [Known dependency issues](quality/upstream.md) | Affected versions, symptoms, workarounds and upstream reports |
| [Test matrix](quality/testing.md) | Platform and feature combinations, success and failure cases, and test commands |
| [Geometry and assembly](quality/geometry.md) | Reference measurements for folding cards, tags, cartons, seals and thick stock |
| [Artwork and print](quality/print.md) | Layout metrics, separation samples and checks against print conditions |
| [Coding conventions](engine/coding.md) | Validation, interfaces and error handling |
| [Contributing](../CONTRIBUTING.md) | Reporting issues, checking dependencies and adding packaging structures |
