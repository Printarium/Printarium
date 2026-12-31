# Test matrix

The integration tests run the newly built prtm in temporary directories. The project examples, fonts and synthetic print conditions use [repository fixtures](../../tests/fixtures) and locally generated files.

## Platforms and build features

The [CI workflow](../../.github/workflows/ci.yml) runs both configurations on Windows x64, Linux x64, macOS on Intel and macOS on Apple silicon. The Linux job also installs the packaged VS Code extension in an isolated profile. The base build exercises deferred loading of fixed-size resources and diagnostics for requests that need typesetting. The full build adds Typst measurements, fonts, embedded content and shared typesetting across entries. See [Building from source](../engine/build.md).

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
```

Record the environment, build features and results for each platform. Compare dimensions, positions, plate values and text across platforms. Compare output paths relative to the package root.

## Commands and outputs

The [build matrix](../../tests/cli_matrix.rs) exercises independent exports of the same design. Compare each planned path with the published file and verify the SHA-256 digest before inspecting the PDF pages. Repeat the original build to confirm an empty change set.

| Input | Expected result |
| --- | --- |
| [PDF/X-4](../../tests/press.rs) | Read the embedded profile, page boxes, matching Info and XMP, trailer IDs, fonts and colour spaces |
| [Processing steps](../../tests/cli_matrix.rs) | Match layer, spot and ISO group to each physical side. Compare separate and layered output. Check the previous files after a conflict |
| [Groups](../../tests/groups.rs) | Match plan and output for mixed trim, explicit blanks and per-page layers. Interleave exports from two entries and verify each proof page against its source PDF and digest |
| [PF library](../../tests/library.rs) | Check clip bounds, face placement, duplex turns, spine width and saddle creep |
| Change the record on a 32 × 32 mm QR card | The print PDF changes. The JSON response contains no payload. A duplicate record key leaves the previous PDF intact |
| Plan a 20 mm code frame on a 40 mm disk | Reject the corner placement before binding a record. A centered frame clears 5 mm but fails at 6 mm |

```sh
cargo test --locked --test cli_matrix --test cli --test cli_json --test project --test groups --test library
```

The [diagnostic matrix](../../tests/cli.rs) covers 24 combinations of check and build, LF and CRLF, the presence or absence of a byte order mark, and three error classes (lexical, syntax and type). Filenames contain spaces and non-ASCII characters. A character outside the Basic Multilingual Plane tests column counting.

The [JSON tests](../../tests/cli_json.rs) check source ranges in imports and a failed delivery with an unchanged previous package. The [print tests](../../tests/press.rs) verify the bound profile, source TAC, effective PPI and failed rebuilds.

The [production tests](../../tests/production.rs) build the [reserved code area](../pf/production.md), change the order of coating and coding, add a late mark and compare the ink checks. A separate record test reads the QR finder pattern on the Black plate and checks that a missing record preserves the previous view.

## Projects, resources and editors

| Test | Inputs | Expected result |
| --- | --- | --- |
| [PM input bindings and options](../../tests/project.rs) | Standalone PF, named PM entries and conflicting export options | Values are scoped to each selected entry. Diagnostics highlight the offending field regardless of declaration order |
| [Export projections](../../tests/native.rs) | Five complete projects and a two-sided trace | Verify page order, box dimensions, mark identity and GLB structure after publication |
| [Multipage layout](../../tests/project.rs) | Source documents with declared imports | Typst and PDF inputs with the same stem can coexist. A missing declared import fails during layout |
| [PDF geometry](../../src/graphics/pdf/tests.rs) | Rotate a page with an offset crop, trim, bleed and UserUnit. Read the geometry of an unselected page | The trim corner maps to the origin. The delivered PDF retains all four bleed distances. Only selected drawings require a resource graph |
| [Long document](../../src/graphics/pdf/tests.rs) | Resolve 513 pages from one PDF | All pages share one parsed document |
| [Module edits](../../tests/lsp/main.rs) | Rename, undo, close or type a partial qualified name | Diagnostics in callers track unsaved buffers. PM group checks and completions follow the current PF entry, including anonymous groups. Positions use UTF-16 |
| [Import completion](../../tests/lsp/import_completion.rs) and [navigation](../../tests/lsp/import_symbols.rs) | Dotted names, parent folders, selected members and aliases | Completion offers public declarations. Renaming a local alias leaves the original declaration intact |
| [Import resolution](../../src/loader/tests.rs) and [editor actions](../../tests/lsp/import_actions.rs) | Generic records, aliased variants, private names, grouped imports and circular dependencies | Constructors keep their original types. Suggestions respect visibility and module boundaries. Organizing imports preserves comments and return types |
| [Editor queries](../../tests/lsp/main.rs) | Incomplete calls, quoted paths, typed locals, imported constructors and PM selectors | Suggestions follow the current slot. Signature help tracks nested calls and implicit commas. Full semantic tokens use the advertised legend and UTF-16 positions |
| [Refactoring](../../tests/lsp/rename.rs) and [formatting](../../tests/lsp/format.rs) | Unopened callers, same-name fields, input overrides, comments and partial ranges | Rename checks symbol identity across files. Formatting preserves syntax and stabilizes after one pass |
| [Quick fixes](../../tests/lsp/fixes.rs) and [print queries](../../tests/lsp/printing.rs) | Multiple errors, stale ranges, spot appearances, units and separate outputs | Edits target the selected error or color literal. Group hints follow the selected PF expression |
| [VS Code](../../editors/vscode/README.md#build-and-test) | Restricted mode, a single file, PM entries and a multi-root workspace | An isolated installation tests completion, automatic imports, unused import removal, sorting, navigation, rename, formatting, symbols, type hints, colors, corrections and build outputs |
| [Path resolution](../../src/loader/tests.rs) | NFC, conflicting case, reserved names, paths outside the root and links | A unique spelling resolves to the file on disk. Ambiguous names and paths outside the root produce diagnostics |
| [Output publication](../../src/publish/tests.rs) | Input overlap, redirects, hand edits and interrupted directory switches | Publication preserves unrecognized files and recovers a complete directory or archive |

## Language and numeric behavior

The [PF grammar](../pf/grammar.lark) and [PM grammar](../pf/pm.lark) use Lark’s LALR parser. PF expects layout tokens from the lexer. PM uses the contextual lexer. The [iteration tests](../../tests/iteration.rs) check typed inputs, loop order, filters, nesting and bounded evaluation. An entry has one anonymous `emit` or one or more named groups. Each group yields a nonempty array of parts or graphics. Check array slices and page order against the declared group.

The [folded sum](../../tests/fixtures/recursion.pf) produces a 42 × 42 mm sheet. The call `count(6)` returns 21. In `false and (1 / 0 == 0)`, short-circuit evaluation skips the right operand. A binding evaluates its right-hand side even if the program never reads the bound value.

| Expression | Result | Property |
| --- | --- | --- |
| `72pt` and `1pt * 72` | 25.4 mm and 25,400,016 nm | Order of conversion and rounding |
| `0.0000005mm` and `0.0000015mm` | 0 nm and 2 nm | Round ties to even |
| `8 / 4 / 2`, `-7 / 2` and `-7 % 2` | 1, −3 and −1 | Left associativity, truncation and remainder |
| `9007199254.740993mm * 1.0` | 9,007,199,254,740,993 nm | Multiplying a length by a real number |
| `math.real(9007199254740993)` | 9007199254740992.0 | Floating-point conversion |
| `text(1e-5)` | "0.00001" | Decimal formatting |

## Where errors first surface

| Input | First diagnostic |
| --- | --- |
| [Unexpected semicolon](../../tests/cli.rs) | The parser expects a newline at line 1, column 14 |
| [Adding a length to an angle](../../tests/cli.rs) | Type checking, line 1, column 9 |
| [Function cycle](../../src/check/tests.rs) | Static checking rejects recursive calls |
| [Arc with radii 5 and 6, a tint of 1.2, or overprint with an appearance color](../../tests/design.rs) | Evaluation of the path, color or stroke constructor |
| [Contact with a missing or identical part](../../tests/fit.rs) | Evaluation resolves named contact targets once all parts are known |
| [Hangtag with a missing image](../../tests/fixtures/tag/tag.pf) | With tests/fixtures as the root, the dieline builds. Rendering the artwork requires the image |
| [Fragment spanning two pages](../../tests/fixtures/measure/pages.typ) | art.typst reports a layout error. The fixed-size frame still provides enough information for a dieline |
| [Inconsistent fold loop](../../tests/fixtures/cycle/conflict.pf) | The pose solver finds two paths with different results |
| [Conflicting definitions of the same ink](../../src/plates/tests.rs) | Artwork composition reports both sources. The dieline can still build separately |

For numerical references, see [geometry and assembly](geometry.md) and [artwork and print](print.md).
