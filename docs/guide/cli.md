# The prtm command line

[Projects](projects.md) · [Outputs](outputs.md) · [Print checks](preflight.md) · [Editors](editors.md)

Use `prtm check` to check source files, `prtm build --plan --json` to inspect planned exports and `prtm build` to publish the files.

## Command reference

Brackets mark optional arguments.

```text
prtm check [FILE] [--entry KEY] [--json]
prtm build [FILE] [--entry KEY] [--export NAME]
           [--record FILE.json] [--view VIEW] [--profile KEY]
           [--plan] [--out PATH] [--json]
prtm lsp
```

Run `prtm --version` to identify the installed compiler and `prtm build --help` to list the options. Use `prtm lsp` for editor integration over standard input and output.

## Selecting entry points

| Input | Root | Selection |
| --- | --- | --- |
| No file | Working directory | `Printarium.pm` |
| `press.pm` | Directory of that file | The named PM project |
| `card.pf` | Directory of that file | The PF design with its input defaults, independently of adjacent PM files |

Use `--entry KEY` to narrow the entry selection. A project can have several entries for the same PF with distinct inputs. With explicit exports, a regular build evaluates the referenced entries. Source checks and design views can select an entry with no exports.

## check

Run these commands in the [card project](projects.md#build-configuration).

```sh
prtm check card.pf
prtm check
prtm check --entry Sample --json
```

The first checks the standalone card. The second checks A, B and Sample. The third checks Sample only. Checks cover PM syntax, entry and profile references, PF imports, input bindings, types and group names. A build plan evaluates the design, loads resources, selects actual marks and checks filenames.

## build

Use the same project to compare the design and the encoded files.

```sh
prtm build --plan --json
prtm build
prtm build --entry A --out a.zip
prtm build --entry Sample --view proof
prtm build --export combined --view proof --out combined-preview
```

The full build writes three PDFs. The archive contains `small.pdf` and `combined.pdf`. The sample produces a source proof. The final command renders the actual `combined.pdf` pages as PNG files.

### Options

| Option | Effect |
| --- | --- |
| `--entry KEY` | Select one entry for `check` or `build` |
| `--json` | Write one machine-readable result for either command |
| `--export NAME` | Build one named export. Automatic export names are available from a full plan |
| `--plan` | Run the build and compare with prior output without publishing |
| `--out PATH` | Set the directory or ZIP archive relative to the working directory |
| `--view VIEW` | Choose `proof`, `artwork`, `tool`, `plates`, `softproof`, `model`, `textures` or `svg`. See [review paths](outputs.md#review-paths) |
| `--profile KEY` | Select the PM profile for `--view softproof` |
| `--record FILE.json` | Supply one UTF-8 JSON object with distinct keys and string values, up to 64 KiB |

Only `proof` combines with `--export`. It needs a complete PDF export. For a subset, use a separate output path such as `--out small-only`. A subset plan without `--out` compares against `build-selection/`. To inspect changes for a particular target, use the same `--out` in the plan and the build.

An artwork page waiting for a variable record has a pending `record` check in the plan. Pass `--record` to draw and verify the symbol. A positioning frame for later coding requires no record.

## JSON results for check and build

Read `schema` and `ok` first. The schema is `printarium.result/3`. A successful plan gives the intended file map. Read the new files from disk only when `published` is true.

| Field | Meaning |
| --- | --- |
| `phase` | `check`, `plan`, `build` or `view`. A plan of a view reports `plan` |
| `entries[]` | Selected `key` and project-relative `file` |
| `exports[]` | Selected export specifications, including entry, group, selectors, format and grouping. A source check lists explicit declarations |
| `root` | Output path. Resolve a relative root from the working directory |
| `files[]` | Relative `path` and `role`. Published files include `bytes` and `sha256`. A ZIP path is a member name |
| `files[].export` | Export name, with `entry`, `group` and `format` for exported files |
| `files[].profile_sha256` | Digest of the selected output profile when used |
| `files[].pages[]` | Ordered PDF page map |
| `views[]` | View name, entry and data. Source views can have a path prefix. An export proof includes its source PDF details in `data` |
| `checks[]` | Check name and status with its location and requirement where applicable |
| `changes` | `added`, `modified` and `removed` paths against the previous managed output. Pending content can change the comparison |
| `diagnostics[]` | Code, active entry, message and, when available, a path and source range |

### Following a page

In the [two-card example](outputs.md#delivery), page 2 of `cards.pdf` has group `cards`, item `0`, part `first` and side `reverse`. Pages start at 1. PF item indices start at 0. Filtering retains original item indices.

- `trim_mm` gives width and height. `thickness_mm` gives material thickness. A file-level value is null when pages differ.
- `bounds_mm` gives the artwork envelope before extra media margin. `bleed` includes requested and available distances.
- `placements` describes placed artwork. A single imported page can also supply `source` and `source_page`. `tiles` lists placement keys, origins and sizes in millimeters.
- `bindings` describes selected technical marks, including geometry, kind and the encoded layer, spot ink and processing step where applicable.
- `variables` identifies variable frames. `rasters` and `source_tac` hold resolution and ink coverage evidence where available.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | Source, evaluation, encoding, validation or publication failure |
| 2 | Command-line usage error, reported on standard error |

A source diagnostic uses one-based Unicode scalar line and column numbers with an exclusive end. A failure before publication preserves the previous managed output.
