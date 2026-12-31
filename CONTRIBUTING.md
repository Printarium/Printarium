# Contributing to Printarium

A small reproducible example, a measurement, or a correction to the documentation is a useful contribution. A good first exercise is to change one dimension or fold angle in [the folding card](README.md#your-first-folding-card). Predict what will move, then compare the dieline and the model.

## Where to start

| Area | Example contribution | Reference |
| --- | --- | --- |
| Dependencies | Check whether a merged fix has shipped and rerun the original example | [Known issues](docs/quality/upstream.md) |
| Syntax highlighting | Check how the editor colors the exponent and unit in `1.5e-3mm` and a `//` inside a string | [TextMate grammar](editors/vscode/syntaxes/pf.tmLanguage.json), [token tests](editors/vscode/test/grammar.test.cjs) |
| Completion and navigation | Rename a function in an unsaved module. Check the suggestions after `g.`, hover text and definition in a caller | [Language features](src/lsp/features.rs), [LSP tests](tests/lsp/main.rs) |
| Performance | Find repeated parsing, typesetting or rasterization during an edit or a project with several entries | [Computation and reuse](docs/engine/architecture.md#computation-and-reuse) |
| Print requirements | Document when a bleed, resolution, spot ink or ink coverage rule applies and test its boundaries | [Color](docs/pf/color.md), [preflight checks](docs/guide/preflight.md) |
| Production steps | Check how changing the order of a coating and a coding step affects a protected area | [Production steps and checks](docs/pf/production.md) |
| PF library | Add a sheet layout, binding or packaging example. Check page order, dimensions and fold directions | [PF library](library/README.md) |

## Reviewing dependencies

A monthly review or a check before a release can cover one group of dependencies at a time. Start with the [existing reports](docs/quality/upstream.md).

1. Compare [Cargo.toml](Cargo.toml) with [Cargo.lock](Cargo.lock) for Rust, and [package.json](editors/vscode/package.json) with [package-lock.json](editors/vscode/package-lock.json) for the extension. To see which packages use the PDF backend, run `cargo tree --locked --all-features -i krilla`.
2. Record the date, pinned and candidate versions, affected features and links to fixes or release notes. Typst dependencies use exact versions, so the published release matters.
3. Track four separate facts. Has the fix merged? Has it shipped? Does Printarium use that release? Has the original case passed here? A report on any one of these points is useful.

When updating a dependency, change the manifest and lockfile together. Reproduce the original issue on each affected target and platform before deciding whether to retire a workaround.

For example, the [Typst image ICC issue](docs/quality/upstream.md#typst-replaces-image-icc-profiles) requires checking the PDF image's color space and the colors it produces. A pixel hash alone misses a change of profile.

## Verifying a change

### Runnable documentation

Give each tested code block a stable name in a Markdown comment, such as `<!-- example folding-card/card.pf -->`, immediately before its fence. The [example reader](tests/guide/mod.rs) finds the block by name and checks the language against the file extension. The [guide tests](tests/project.rs) build named PF and PM pairs, open the PDFs and compare their filenames with the tutorial. Run `cargo test --locked --test project published_guides` after editing these examples or the packaged card.

### Editor support

Compare highlighting with the [PF and PM lexer](src/syntax/lexer.rs) for complete code, partial input and recovery after an error. The language server, `prtm lsp`, provides completion, diagnostics and navigation. It uses the [PF built-ins](src/check/builtins.rs) and [PM field table](src/pm.rs).

Useful cases include private functions appearing in another module's completions, unsaved edits in imported files and UTF-16 positions around characters outside the Basic Multilingual Plane.

Run `cargo test --locked --test lsp` from the repository root. For extension work, run `npm ci` and `npm test` in editors/vscode. Changes to commands, PM configuration or package contents also warrant an [isolated VSIX test](editors/vscode/README.md#build-and-test).

### Performance

Measure editing latency, static checks, evaluation and individual outputs separately. The following commands use the same synthetic carton and the newly compiled binary. On Windows the binary is prtm.exe.

```sh
cargo build --release --locked --all-features
target/release/prtm check tests/fixtures/box.pf
target/release/prtm build tests/fixtures/box.pf --view model --out review/bench/model
```

Keep the machine, inputs, build features, output conditions and measurement tools fixed. Report the first run separately, then give the number of repeat runs, median and range. Include peak memory for memory issues.

Read the files back after the change and compare features such as cut coordinates, ink coverage or GLB vertices. If the change affects error handling, check that an unsuccessful build leaves the previous files intact.

### Print rules and corrections

Cite the standard, edition and clause, or describe the process, substrate and measurement conditions a printer has cleared for publication. For empirical findings, include sample size and uncertainty. Use [reported measurements](docs/guide/preflight.md) to check shop-specific limits outside Printarium.

Test just below, at and just above the threshold. Include units, rounding rules and expected results. For effective PPI, keep the pixel dimensions fixed and change the placed size. For documentation corrections, include the relevant passage, proposed wording and evidence.

A request for 3 mm bleed around a custom shape raises several questions. Is the distance measured from the cut line or the page box? Does it include holes? Which edges may stay blank? A useful pair of examples has the same page boxes and the same notched outline, with full coverage around the notch in only one example.

Use the [synthetic regression tests](docs/quality/print.md) to examine `checks[]` in `prtm build --json`. A failed required check must leave the previous package intact.

### Packaging structures

The [rectangular sleeve](library/packaging/README.md#rectangular-sleeve) shows how to distribute a standalone PF module. Include the dimension reference, face numbers, a minimal import example and measurable results. Use `--view tool` to check cuts and creases and `--view model` for fold directions, seams and clearance. To verify the example, run `cargo test --locked --test design packaging_sleeve`.

Ordinary PF modules can combine shapes, artwork and finishing operations. A proposal for a language primitive should identify what PF cannot currently express and provide a minimal valid example and a counterexample. Each compiler release supplies one grammar and its matching standard library.

## Issues and pull requests

Check existing discussions first. A report or pull request focused on one change is easier to reproduce and review.

- For a bug, include the operating system, `prtm --version`, build features, minimal files, command, expected outcome and actual result. For editor issues, add the editor and extension versions, edit sequence and cursor position.
- For a change, explain its purpose and affected outputs. Include verification steps and any limits on what you tested. Report Windows and Linux results separately. A regression test should fail on the previous behavior. See the [Rust conventions](docs/engine/coding.md#verification) and [test matrix](docs/quality/testing.md).
- For public examples, use synthetic material that you can share. Check for client artwork, traceable codes, restricted fonts or ICC profiles, machine paths and private metadata. Shared fixtures belong in tests/fixtures. Complete product projects live in their own repositories, and generated files stay in the local build directory.
